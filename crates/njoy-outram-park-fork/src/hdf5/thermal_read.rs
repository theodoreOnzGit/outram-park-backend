// SPDX-License-Identifier: AGPL-3.0-only

//! **Read an OpenMC-format thermal-scattering (`data_thermal`) `.h5` file.**
//!
//! Decodes the `incoherent_inelastic` continuous angle-energy representation
//! (matching `IncoherentInelasticAE` in OpenMC's `src/secondary_thermal.cpp`,
//! the format used by `c_H_in_H2O.h5` in ENDF/B-VIII.0).

use std::collections::BTreeMap;
use std::path::Path;

use hdf5_pure::{AttrValue, File};

use crate::error::NjoyError;

/// One incident energy's continuous `incoherent_inelastic` emission table.
#[derive(Debug, Clone)]
pub struct ReadThermalContinuous {
    pub e_out: Vec<f64>,
    pub pdf: Vec<f64>,
    pub cdf: Vec<f64>,
    /// Row-major `(e_out.len() × n_mu)` outgoing cosine values.
    pub cosines: Vec<f64>,
    pub n_mu: usize,
}

/// Decoded contents of one temperature group from an OpenMC `data_thermal` `.h5`.
#[derive(Debug, Clone)]
pub struct ReadThermal {
    pub name: String,
    pub temperature_label: String,
    pub temperature_k: f64,
    pub awr: f64,
    pub energy_max_ev: f64,
    pub inel_xs_e: Vec<f64>,
    pub inel_xs: Vec<f64>,
    pub inel_emit_e: Vec<f64>,
    pub continuous: Vec<ReadThermalContinuous>,
}

fn e(m: String) -> NjoyError {
    NjoyError::Hdf5(m)
}

fn sorted(attrs: std::collections::HashMap<String, AttrValue>) -> BTreeMap<String, AttrValue> {
    attrs.into_iter().collect()
}

fn attr_f64(attrs: &BTreeMap<String, AttrValue>, k: &str) -> Option<f64> {
    match attrs.get(k)? {
        AttrValue::F64(v) => Some(*v),
        AttrValue::F64Array(v) => v.first().copied(),
        AttrValue::I32(v) => Some(f64::from(*v)),
        AttrValue::I64(v) => Some(*v as f64),
        _ => None,
    }
}

fn attr_str(attrs: &BTreeMap<String, AttrValue>, k: &str) -> Option<String> {
    match attrs.get(k)? {
        AttrValue::String(s) => Some(s.trim_end_matches('\0').to_string()),
        AttrValue::StringArray(v) => v.first().map(|s| s.trim_end_matches('\0').to_string()),
        _ => None,
    }
}

fn attr_vec_i64(attrs: &BTreeMap<String, AttrValue>, k: &str) -> Vec<i64> {
    match attrs.get(k) {
        Some(AttrValue::I64Array(v)) => v.clone(),
        Some(AttrValue::I64(v)) => vec![*v],
        Some(AttrValue::I32(v)) => vec![i64::from(*v)],
        _ => Vec::new(),
    }
}

/// Read an OpenMC `data_thermal` HDF5 file for the requested `table_name` and
/// `temp_label` (e.g. `Some("294K")`). Passing `None` picks the first table /
/// first `*K` temperature group.
pub fn read_thermal_selected<P: AsRef<Path>>(
    path: P,
    table_name: Option<&str>,
    temp_label: Option<&str>,
) -> Result<ReadThermal, NjoyError> {
    let bytes = std::fs::read(path.as_ref())?;
    let f = File::from_bytes(bytes).map_err(|x| e(format!("open: {x}")))?;

    let root_attrs = sorted(f.root().attrs().map_err(|x| e(format!("root attrs: {x}")))?);
    if let Some(ft) = attr_str(&root_attrs, "filetype") {
        if ft != "data_thermal" {
            return Err(e(format!(
                "this is a '{ft}' file, not 'data_thermal'"
            )));
        }
    }

    let root_groups = f
        .root()
        .groups()
        .map_err(|x| e(format!("root groups: {x}")))?;
    let name = match table_name {
        Some(want) => {
            if !root_groups.iter().any(|g| g == want) {
                return Err(e(format!(
                    "thermal table '{want}' not found (available: {root_groups:?})"
                )));
            }
            want.to_string()
        }
        None => root_groups
            .first()
            .cloned()
            .ok_or_else(|| e("data_thermal file has no root table group".into()))?,
    };

    let top = f.group(&name).map_err(|x| e(format!("{name}: {x}")))?;
    let top_attrs = sorted(top.attrs().unwrap_or_default());
    let awr = attr_f64(&top_attrs, "atomic_weight_ratio").unwrap_or(1.0);
    let energy_max_ev = attr_f64(&top_attrs, "energy_max").unwrap_or(10.0);

    let sub_groups = top.groups().map_err(|x| e(format!("{name} groups: {x}")))?;
    let temp_labels: Vec<String> = sub_groups
        .into_iter()
        .filter(|g| g.ends_with('K'))
        .collect();
    let temperature_label = match temp_label {
        Some(want) => {
            if !temp_labels.iter().any(|g| g == want) {
                return Err(e(format!(
                    "temperature '{want}' not found in '{name}' (available: {temp_labels:?})"
                )));
            }
            want.to_string()
        }
        None => temp_labels
            .first()
            .cloned()
            .ok_or_else(|| e(format!("'{name}' has no temperature groups")))?,
    };
    let temperature_k = temperature_label
        .trim_end_matches('K')
        .parse::<f64>()
        .map_err(|x| e(format!("bad temperature label '{temperature_label}': {x}")))?;

    let inel_path = format!("{name}/{temperature_label}/inelastic");
    let inel = f
        .group(&inel_path)
        .map_err(|x| e(format!("{inel_path}: {x}")))?;

    let xs_flat = inel
        .dataset("xs")
        .and_then(|d| d.read_f64())
        .map_err(|x| e(format!("{inel_path}/xs: {x}")))?;
    if xs_flat.len() % 2 != 0 {
        return Err(e(format!(
            "{inel_path}/xs length {} is not divisible by 2",
            xs_flat.len()
        )));
    }
    let n_xs = xs_flat.len() / 2;
    let inel_xs_e = xs_flat[..n_xs].to_vec();
    let inel_xs = xs_flat[n_xs..].to_vec();

    let dist_path = format!("{inel_path}/distribution");
    let dist = f
        .group(&dist_path)
        .map_err(|x| e(format!("{dist_path}: {x}")))?;
    let dist_attrs = sorted(dist.attrs().unwrap_or_default());
    let dist_type = attr_str(&dist_attrs, "type").unwrap_or_default();
    if dist_type != "incoherent_inelastic" {
        return Err(e(format!(
            "{dist_path}: unsupported thermal inelastic type '{dist_type}' \
             (expected 'incoherent_inelastic')"
        )));
    }

    let inel_emit_e = dist
        .dataset("energy")
        .and_then(|d| d.read_f64())
        .map_err(|x| e(format!("{dist_path}/energy: {x}")))?;
    let eo_dset = dist
        .dataset("energy_out")
        .map_err(|x| e(format!("{dist_path}/energy_out: {x}")))?;
    let eo_flat = eo_dset
        .read_f64()
        .map_err(|x| e(format!("{dist_path}/energy_out: {x}")))?;
    let eo_attrs = sorted(eo_dset.attrs().unwrap_or_default());
    let offsets = attr_vec_i64(&eo_attrs, "offsets");
    if offsets.len() != inel_emit_e.len() {
        return Err(e(format!(
            "{dist_path}/energy_out offsets len {} != energy len {}",
            offsets.len(),
            inel_emit_e.len()
        )));
    }
    if eo_flat.len() % 5 != 0 {
        return Err(e(format!(
            "{dist_path}/energy_out flat len {} is not divisible by 5",
            eo_flat.len()
        )));
    }
    let n_eo = eo_flat.len() / 5;

    let mu_flat = dist
        .dataset("mu")
        .and_then(|d| d.read_f64())
        .map_err(|x| e(format!("{dist_path}/mu: {x}")))?;
    if mu_flat.len() % 3 != 0 {
        return Err(e(format!(
            "{dist_path}/mu flat len {} is not divisible by 3",
            mu_flat.len()
        )));
    }
    let n_mu_total = mu_flat.len() / 3;
    let mu_x = &mu_flat[..n_mu_total];

    let mut continuous = Vec::with_capacity(inel_emit_e.len());
    for i in 0..inel_emit_e.len() {
        let start = offsets[i] as usize;
        let end = if i + 1 < offsets.len() {
            offsets[i + 1] as usize
        } else {
            n_eo
        };
        if end < start + 2 || end > n_eo {
            return Err(e(format!(
                "{dist_path}/energy_out bad slice {start}..{end} (n_eo={n_eo})"
            )));
        }
        let e_out = eo_flat[start..end].to_vec();
        let pdf = eo_flat[n_eo + start..n_eo + end].to_vec();
        let cdf = eo_flat[2 * n_eo + start..2 * n_eo + end].to_vec();
        let row4 = &eo_flat[4 * n_eo + start..4 * n_eo + end];
        let n_mu = (row4[1] - row4[0]).round() as usize;
        if n_mu == 0 {
            return Err(e(format!(
                "{dist_path}/energy_out[{i}]: inferred n_mu == 0"
            )));
        }
        let mu_start = row4[0].round() as usize;
        let mu_len = (end - start) * n_mu;
        if mu_start + mu_len > mu_x.len() {
            return Err(e(format!(
                "{dist_path}/mu slice {}..{} out of bounds (len={})",
                mu_start,
                mu_start + mu_len,
                mu_x.len()
            )));
        }
        let cosines = mu_x[mu_start..mu_start + mu_len].to_vec();
        continuous.push(ReadThermalContinuous {
            e_out,
            pdf,
            cdf,
            cosines,
            n_mu,
        });
    }

    Ok(ReadThermal {
        name,
        temperature_label,
        temperature_k,
        awr,
        energy_max_ev,
        inel_xs_e,
        inel_xs,
        inel_emit_e,
        continuous,
    })
}
