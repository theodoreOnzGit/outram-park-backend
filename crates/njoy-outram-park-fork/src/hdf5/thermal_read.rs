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
    /// The elastic channel, from the temperature's `elastic` group.
    pub elastic: ReadThermalElastic,
}

/// The `elastic` group of one temperature (OpenMC `ThermalData::ThermalData`,
/// `src/thermal.cpp`; writers in `openmc/data/thermal.py`).
#[derive(Debug, Clone)]
pub enum ReadThermalElastic {
    /// No `elastic` group (liquids).
    None,
    /// `CoherentElastic`: Bragg-edge energies \[eV\] and cumulative structure
    /// factors \[eV b\].
    Coherent {
        bragg_edges: Vec<f64>,
        factors: Vec<f64>,
    },
    /// `IncoherentElastic`: bound cross section \[b\] and Debye-Waller
    /// integral \[1/eV\].
    Incoherent { bound_xs: f64, debye_waller: f64 },
}

/// Read the `elastic` group, when there is one. The discrete and mixed forms
/// are refused by name rather than dropped.
fn read_elastic(f: &File, temperature_path: &str) -> Result<ReadThermalElastic, NjoyError> {
    let group = match f.group(temperature_path) {
        Ok(g) => g,
        Err(x) => return Err(e(format!("{temperature_path}: {x}"))),
    };
    let members = match group.groups() {
        Ok(m) => m,
        Err(x) => return Err(e(format!("{temperature_path} groups: {x}"))),
    };
    if !members.iter().any(|g| g == "elastic") {
        return Ok(ReadThermalElastic::None);
    }
    let path = format!("{temperature_path}/elastic");
    let elastic = match f.group(&path) {
        Ok(g) => g,
        Err(x) => return Err(e(format!("{path}: {x}"))),
    };
    let dataset = match elastic.dataset("xs") {
        Ok(d) => d,
        Err(x) => return Err(e(format!("{path}/xs: {x}"))),
    };
    let data = match dataset.read_f64() {
        Ok(d) => d,
        Err(x) => return Err(e(format!("{path}/xs: {x}"))),
    };
    let kind = match dataset.attrs() {
        Ok(a) => attr_str(&sorted(a), "type").unwrap_or_default(),
        Err(x) => return Err(e(format!("{path}/xs attrs: {x}"))),
    };
    match kind.as_str() {
        "CoherentElastic" if data.len() % 2 == 0 && !data.is_empty() => {
            let n = data.len() / 2;
            Ok(ReadThermalElastic::Coherent {
                bragg_edges: data[..n].to_vec(),
                factors: data[n..].to_vec(),
            })
        }
        "IncoherentElastic" if data.len() == 2 => Ok(ReadThermalElastic::Incoherent {
            bound_xs: data[0],
            debye_waller: data[1],
        }),
        other => Err(e(format!(
            "{path}: unsupported thermal elastic form '{other}' ({} values)",
            data.len()
        ))),
    }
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

/// The root attribute `nuclides` and the temperatures of one table of a
/// `data_thermal` file, without reading its cross sections
/// (`ThermalScattering::ThermalScattering`, `src/thermal.cpp`).
#[derive(Debug, Clone, PartialEq)]
pub struct ThermalHeader {
    /// Table name, e.g. `c_Graphite`.
    pub table: String,
    /// The nuclides the table binds to.
    pub nuclides: Vec<String>,
    /// `(label, temperature [K])` for every temperature group, from `kTs`.
    pub temperatures: Vec<(String, f64)>,
}

/// Read the [`ThermalHeader`] of the first table in `path`.
///
/// # Errors
///
/// An unreadable file, or one without a `nuclides` attribute or `kTs`.
pub fn read_thermal_header<P: AsRef<Path>>(path: P) -> Result<ThermalHeader, NjoyError> {
    let bytes = std::fs::read(path.as_ref())?;
    let f = File::from_bytes(bytes).map_err(|x| e(format!("open: {x}")))?;
    let groups = f.root().groups().map_err(|x| e(format!("root groups: {x}")))?;
    let table = groups.first().cloned().ok_or_else(|| e("data_thermal file has no table".into()))?;
    let top = f.group(&table).map_err(|x| e(format!("{table}: {x}")))?;
    let attrs = sorted(top.attrs().map_err(|x| e(format!("{table} attrs: {x}")))?);
    let nuclides: Vec<String> = match attrs.get("nuclides") {
        Some(
            AttrValue::AsciiStringArray(v) | AttrValue::StringArray(v) | AttrValue::VarLenAsciiArray(v),
        ) => v.iter().map(|s| s.trim_end_matches('\0').to_string()).collect(),
        // A one-element list reads back as a single string.
        Some(AttrValue::AsciiString(s) | AttrValue::String(s)) => {
            vec![s.trim_end_matches('\0').to_string()]
        }
        other => return Err(e(format!("{table}: no `nuclides` list (found {other:?})"))),
    };
    let kts = f.group(&format!("{table}/kTs")).map_err(|x| e(format!("{table}/kTs: {x}")))?;
    let mut temperatures = Vec::new();
    for label in kts.datasets().map_err(|x| e(format!("{table}/kTs: {x}")))? {
        let kt = kts
            .dataset(&label)
            .and_then(|d| d.read_f64())
            .map_err(|x| e(format!("{table}/kTs/{label}: {x}")))?;
        let Some(&kt) = kt.first() else {
            return Err(e(format!("{table}/kTs/{label} is empty")));
        };
        temperatures.push((label, kt / crate::common::phys::BK_EV_PER_K));
    }
    Ok(ThermalHeader { table, nuclides, temperatures })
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

    let elastic = read_elastic(&f, &format!("{name}/{temperature_label}"))?;

    Ok(ReadThermal {
        elastic,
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

#[cfg(test)]
mod tests {
    use super::*;
    use hdf5_pure::FileBuilder;

    /// A file with `c_X/294K/elastic/xs` of the given type, or no group.
    fn file(elastic: Option<(&str, &[f64])>) -> File {
        let mut b = FileBuilder::new();
        let mut table = b.create_group("c_X");
        let mut temperature = table.create_group("294K");
        if let Some((kind, data)) = elastic {
            let mut group = temperature.create_group("elastic");
            group
                .create_dataset("xs")
                .with_f64_data(data)
                .set_attr("type", AttrValue::AsciiString(kind.into()));
            temperature.add_group(group.finish());
        }
        table.add_group(temperature.finish());
        b.add_group(table.finish());
        File::from_bytes(b.finish().unwrap()).unwrap()
    }

    #[test]
    fn elastic_forms_are_read_and_unknown_ones_refused() {
        let read = |f: File| read_elastic(&f, "c_X/294K");
        assert!(matches!(read(file(None)), Ok(ReadThermalElastic::None)));
        let coherent = read(file(Some(("CoherentElastic", &[0.01, 0.02, 1.0, 3.0]))));
        let Ok(ReadThermalElastic::Coherent {
            bragg_edges,
            factors,
        }) = coherent
        else {
            panic!("{coherent:?}");
        };
        assert_eq!(bragg_edges, [0.01, 0.02]);
        assert_eq!(factors, [1.0, 3.0]);
        let incoherent = read(file(Some(("IncoherentElastic", &[80.0, 25.0]))));
        assert!(matches!(
            incoherent,
            Ok(ReadThermalElastic::Incoherent { bound_xs, debye_waller })
                if bound_xs == 80.0 && debye_waller == 25.0
        ));
        let refused = read(file(Some(("Sum", &[1.0, 2.0]))));
        assert!(refused.unwrap_err().to_string().contains("'Sum'"));
    }
}
