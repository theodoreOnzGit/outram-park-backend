// SPDX-License-Identifier: AGPL-3.0-only

//! Thermal scattering ACE to OpenMC HDF5 (gh:#2234): a translation of
//! `ThermalScattering.from_ace` and `export_to_hdf5` (`openmc/data/thermal.py`
//! and `thermal_angle_energy.py`, OpenMC commit 617d35a, MIT; see NOTICE).
//!
//! **Deviation:** upstream guesses an unknown table name by fuzzy match
//! (`difflib`); here it is refused, and the caller passes the name.
//!
//! V&V: `verification_and_validation/hdf5_from_ace/README.md`.

use crate::acer::read::RawAceTable;
use crate::hdf5::from_ace::{Ace, ATOMIC_SYMBOL, EV_PER_MEV, K_BOLTZMANN};
use crate::hdf5::nuclide_laws::{CosineRow, EnergyOutRow, Tabulated1D, TabulatedEnergyOut, TabulatedLaw};
use crate::NjoyError;
use hdf5_pure::{AttrValue, Datatype, DatatypeByteOrder, EnumMember, FileBuilder, GroupBuilder};

/// Bragg edges [eV] and structure factors [eV b].
#[derive(Debug, Clone, PartialEq)]
pub struct Coherent {
    pub bragg_edges: Vec<f64>,
    pub factors: Vec<f64>,
}

/// Incoherent elastic: cross section and, per energy, discrete cosines.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoherent {
    pub xs: Tabulated1D,
    pub mu_out: Vec<Vec<f64>>,
}

/// The elastic reaction.
#[derive(Debug, Clone, PartialEq)]
pub enum Elastic {
    Coherent(Coherent),
    Incoherent(Incoherent),
    Mixed(Coherent, Incoherent),
    /// Analytic incoherent elastic from the ENDF file (OpenMC's
    /// `IncoherentElastic` with `IncoherentElasticAE`).
    IncoherentEndf(IncoherentAnalytic),
    /// Coherent plus analytic incoherent, both from the ENDF file
    /// (`Sum` with `MixedElasticAE`).
    MixedEndf(Coherent, IncoherentAnalytic),
}

/// Characteristic bound cross section \[barn\] and Debye-Waller integral
/// \[1/eV\] of incoherent elastic scattering.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IncoherentAnalytic {
    pub bound_xs: f64,
    pub debye_waller: f64,
}

/// The inelastic secondary distribution.
#[derive(Debug, Clone, PartialEq)]
pub enum Inelastic {
    /// Equiprobable or skewed discrete energies and cosines.
    Discrete {
        /// `(n_energy, n_out)` outgoing energies [eV].
        energy_out: Vec<f64>,
        /// `(n_energy, n_out, n_mu)` cosines.
        mu_out: Vec<f64>,
        shape: [u64; 3],
        skewed: bool,
    },
    /// Continuous outgoing energy, discrete cosines.
    Continuous(TabulatedEnergyOut),
}

/// One thermal scattering table at one temperature.
#[derive(Debug, Clone, PartialEq)]
pub struct ThermalData {
    pub name: String,
    pub atomic_weight_ratio: f64,
    pub energy_max: f64,
    pub kt_ev: f64,
    pub temperature: String,
    pub nuclides: Vec<String>,
    pub inelastic_xs: Tabulated1D,
    pub inelastic: Inelastic,
    pub elastic: Option<Elastic>,
}

fn lin_lin(x: Vec<f64>, y: Vec<f64>) -> Tabulated1D {
    let n = x.len() as i64;
    Tabulated1D { x, y, breakpoints: vec![n], interpolation: vec![2] }
}

/// `p = 1/n` and its running sum.
fn uniform_discrete(mu: Vec<f64>) -> CosineRow {
    let p = vec![1.0 / mu.len() as f64; mu.len()];
    let mut sum = 0.0;
    let c = p.iter().map(|v| {
        sum += v;
        sum
    });
    let c = c.collect();
    CosineRow { mu, p, c, interpolation: 0 }
}

/// `get_thermal_name`, without the fuzzy guess.
fn thermal_name(ace_name: &str) -> Option<String> {
    let lower = ace_name.to_lowercase();
    THERMAL_NAMES
        .iter()
        .find(|(proper, _)| *proper == ace_name)
        .or_else(|| THERMAL_NAMES.iter().find(|(_, names)| names.contains(&lower.as_str())))
        .map(|(proper, _)| (*proper).to_string())
}

/// The naturally occurring isotopes of `element`, in upstream's order.
pub fn natural_isotope_names(element: &str) -> Vec<&'static str> {
    NATURAL_ISOTOPES
        .iter()
        .copied()
        .filter(|n| {
            n.strip_prefix(element).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect()
}

impl Ace {
    fn incoherent(&self, xs_at: usize, n_mu: usize, mu_at: usize) -> Option<Incoherent> {
        let n = self.uint(xs_at)?;
        let xs = lin_lin(self.ev(xs_at + 1, n)?, self.span(xs_at + 1 + n, n)?);
        let mu_out = (0..n).map(|i| self.span(mu_at + i * n_mu, n_mu)).collect::<Option<Vec<_>>>()?;
        Some(Incoherent { xs, mu_out })
    }

    fn continuous(&self, energy: &[f64]) -> Option<Inelastic> {
        let n_mu = self.nxs(3).checked_sub(1)?;
        let n = energy.len();
        let start = self.jxs(3);
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            let locator = self.uint(start + i)?;
            let n_out = self.uint(start + n + i)?;
            let (mut e_out, mut p, mut c, mut cosines) = (vec![], vec![], vec![], vec![]);
            for j in 0..n_out {
                let at = locator + j * (n_mu + 3);
                e_out.push(self.x(at + 1)? * EV_PER_MEV);
                p.push(self.x(at + 2)? / EV_PER_MEV);
                c.push(self.x(at + 3)?);
                let mut mu = self.span(at + 4, n_mu)?;
                // Equiprobable, so sorting loses nothing.
                mu.sort_by(f64::total_cmp);
                cosines.push(uniform_discrete(mu));
            }
            // A zero-energy point where the cumulative does not start at zero.
            if *c.first()? > 0.0 {
                e_out.insert(0, 0.0);
                p.insert(0, 0.0);
                c.insert(0, 0.0);
                let dmu = 2.0 / n_mu as f64;
                let (first, last) = (-1.0 + 0.5 * dmu, 1.0 - 0.5 * dmu);
                // `np.linspace`: the last point is the end itself.
                let step = (last - first) / (n_mu as f64 - 1.0);
                let mu = (0..n_mu)
                    .map(|k| match k {
                        0 => first,
                        k if k == n_mu - 1 => last,
                        k => k as f64 * step + first,
                    })
                    .collect();
                cosines.insert(0, uniform_discrete(mu));
            }
            rows.push(EnergyOutRow {
                e_out,
                p,
                c,
                interpolation: 2,
                n_discrete_lines: 0,
                kalbach_r: vec![],
                kalbach_a: vec![],
                cosines,
            });
        }
        Some(Inelastic::Continuous(TabulatedEnergyOut {
            energy: energy.to_vec(),
            breakpoints: vec![n as i64],
            interpolation: vec![2],
            rows,
        }))
    }

    fn discrete(&self, n_energy: usize) -> Option<Inelastic> {
        let n_out = self.nxs(4);
        let n_mu = self.nxs(3);
        let stride = n_mu + 2;
        let words = self.span(self.jxs(3), n_energy * n_out * stride)?;
        let energy_out = words.chunks_exact(stride).map(|r| r[0] * EV_PER_MEV).collect();
        let mu_out = words.chunks_exact(stride).flat_map(|r| r[1..].iter().copied()).collect();
        Some(Inelastic::Discrete {
            energy_out,
            mu_out,
            shape: [n_energy as u64, n_out as u64, n_mu as u64 + 1],
            skewed: self.nxs(7) == 1,
        })
    }

    fn thermal(&self, name: Option<&str>) -> Option<ThermalData> {
        let (ace_name, class) = self.t.header.zaid.split_once('.')?;
        if !class.ends_with('t') {
            return self.refuse("not a thermal scattering table".into());
        }
        let name = match name.map(str::to_string).or_else(|| thermal_name(ace_name)) {
            Some(n) => n,
            None => return self.refuse(format!("unrecognised thermal table {ace_name}: pass its name")),
        };

        let at = self.jxs(1);
        let n = self.uint(at)?;
        let energy = self.ev(at + 1, n)?;
        let xs = self.span(at + 1 + n, n)?;
        let energy_max = *energy.last()?;
        let inelastic = if self.nxs(7) == 2 { self.continuous(&energy)? } else { self.discrete(n)? };
        let inelastic_xs = lin_lin(energy, xs);

        let at = self.jxs(4);
        let kind = self.nxs(5);
        let coherent = || {
            let n = self.uint(at)?;
            Some(Coherent { bragg_edges: self.ev(at + 1, n)?, factors: self.ev(at + 1 + n, n)? })
        };
        let elastic = match (at, kind) {
            (0, _) => None,
            (_, 4) => Some(Elastic::Coherent(coherent()?)),
            (_, 3) => Some(Elastic::Incoherent(self.incoherent(at, self.nxs(6) + 1, self.jxs(6))?)),
            (_, 5) => Some(Elastic::Mixed(
                coherent()?,
                self.incoherent(self.jxs(7), self.nxs(8) + 1, self.jxs(9))?,
            )),
            (_, other) => return self.refuse(format!("unknown elastic mode {other}")),
        };

        let mut nuclides: Vec<String> = Vec::new();
        for &zaid in &self.t.header.iz {
            if zaid <= 0 {
                continue;
            }
            let (z, a) = (usize::try_from(zaid / 1000).ok()?, zaid % 1000);
            let element = *ATOMIC_SYMBOL.get(z)?;
            if element == "H" || element == "Fe" {
                nuclides.push(format!("{element}{a}"));
            } else {
                let whole = format!("{element}0");
                if !nuclides.contains(&whole) {
                    nuclides.push(whole);
                }
                for isotope in natural_isotope_names(element) {
                    if !nuclides.iter().any(|x| x == isotope) {
                        nuclides.push(isotope.to_string());
                    }
                }
            }
        }

        let kt_ev = self.t.header.kt_mev * EV_PER_MEV;
        Some(ThermalData {
            name,
            atomic_weight_ratio: self.t.header.awr,
            energy_max,
            kt_ev,
            temperature: format!("{}K", (kt_ev / K_BOLTZMANN).round_ties_even() as i64),
            nuclides,
            inelastic_xs,
            inelastic,
            elastic,
        })
    }
}

/// Convert a thermal scattering ACE table as
/// `openmc.data.ThermalScattering.from_ace` does. `name` overrides the name
/// guessed from the table's (`c_H_in_H2O`, ...).
///
/// # Errors
/// Not a thermal table, an unrecognised name, or a truncated table.
pub fn thermal_from_ace(t: &RawAceTable, name: Option<&str>) -> Result<ThermalData, NjoyError> {
    let ace = Ace::new(t);
    match ace.thermal(name) {
        Some(d) => Ok(d),
        None => Err(ace.error()),
    }
}

/// h5py's `bool`: an `int8` enumeration. `hdf5-pure` types the base as a
/// `Box`; contained here.
fn bool_type() -> Datatype {
    let base = Datatype::FixedPoint {
        size: 1,
        byte_order: DatatypeByteOrder::LittleEndian,
        signed: true,
        bit_offset: 0,
        bit_precision: 8,
    };
    let member = |name: &str, v: u8| EnumMember { name: name.to_string(), value: vec![v] };
    Datatype::Enumeration {
        size: 1,
        base_type: Box::new(base),
        members: vec![member("FALSE", 0), member("TRUE", 1)],
    }
}

fn ascii(s: &str) -> AttrValue {
    AttrValue::AsciiString(s.into())
}

/// A `(rows, n)` dataset from equal-length rows.
fn matrix(g: &mut GroupBuilder, name: &str, rows: &[Vec<f64>]) {
    let n = rows.first().map_or(0, Vec::len);
    g.create_dataset(name)
        .with_shape(&[rows.len() as u64, n as u64])
        .with_f64_data(&rows.concat());
}

fn coherent_xs(g: &mut GroupBuilder, name: &str, c: &Coherent) {
    g.create_dataset(name)
        .with_shape(&[2, c.bragg_edges.len() as u64])
        .with_f64_data(&[c.bragg_edges.as_slice(), &c.factors].concat())
        .set_attr("type", ascii("CoherentElastic"));
}

fn coherent_distribution(g: &mut GroupBuilder, c: &Coherent) {
    g.set_attr("type", ascii("coherent_elastic"));
    coherent_xs(g, "coherent_xs", c);
}

fn incoherent_distribution(g: &mut GroupBuilder, i: &Incoherent) {
    g.set_attr("type", ascii("incoherent_elastic_discrete"));
    matrix(g, "mu_out", &i.mu_out);
}

fn analytic_xs(g: &mut GroupBuilder, name: &str, a: &IncoherentAnalytic) {
    g.create_dataset(name)
        .with_f64_data(&[a.bound_xs, a.debye_waller])
        .set_attr("type", ascii("IncoherentElastic"));
}

fn analytic_distribution(g: &mut GroupBuilder, a: &IncoherentAnalytic) {
    g.set_attr("type", ascii("incoherent_elastic"));
    g.create_dataset("debye_waller").with_f64_data(&[a.debye_waller]).with_shape(&[]);
}

fn write_elastic(t: &mut GroupBuilder, elastic: &Elastic) {
    let mut rx = t.create_group("elastic");
    match elastic {
        Elastic::Coherent(c) => coherent_xs(&mut rx, "xs", c),
        Elastic::Incoherent(i) => i.xs.write(&mut rx, "xs"),
        Elastic::Mixed(c, i) => {
            let mut sum = rx.create_group("xs");
            sum.set_attr("type", ascii("Sum"));
            sum.set_attr("n", AttrValue::I64(2));
            coherent_xs(&mut sum, "func_1", c);
            i.xs.write(&mut sum, "func_2");
            rx.add_group(sum.finish());
        }
        Elastic::IncoherentEndf(a) => analytic_xs(&mut rx, "xs", a),
        Elastic::MixedEndf(c, a) => {
            let mut sum = rx.create_group("xs");
            sum.set_attr("type", ascii("Sum"));
            sum.set_attr("n", AttrValue::I64(2));
            coherent_xs(&mut sum, "func_1", c);
            analytic_xs(&mut sum, "func_2", a);
            rx.add_group(sum.finish());
        }
    }
    let mut d = rx.create_group("distribution");
    match elastic {
        Elastic::Coherent(c) => coherent_distribution(&mut d, c),
        Elastic::Incoherent(i) => incoherent_distribution(&mut d, i),
        Elastic::Mixed(c, i) => {
            d.set_attr("type", ascii("mixed_elastic"));
            let mut g = d.create_group("coherent");
            coherent_distribution(&mut g, c);
            d.add_group(g.finish());
            let mut g = d.create_group("incoherent");
            incoherent_distribution(&mut g, i);
            d.add_group(g.finish());
        }
        Elastic::IncoherentEndf(a) => analytic_distribution(&mut d, a),
        Elastic::MixedEndf(c, a) => {
            d.set_attr("type", ascii("mixed_elastic"));
            let mut g = d.create_group("coherent");
            coherent_distribution(&mut g, c);
            d.add_group(g.finish());
            let mut g = d.create_group("incoherent");
            analytic_distribution(&mut g, a);
            d.add_group(g.finish());
        }
    }
    rx.add_group(d.finish());
    t.add_group(rx.finish());
}

/// Write `data` as `ThermalScattering.export_to_hdf5` does.
///
/// # Errors
/// An inconsistent distribution, or the file cannot be written.
pub fn write_thermal<P: AsRef<std::path::Path>>(path: P, data: &ThermalData) -> Result<(), NjoyError> {
    let mut b = FileBuilder::new();
    b.set_attr("filetype", ascii("data_thermal"));
    b.set_attr("version", AttrValue::I64Array(vec![3, 0]));

    let mut g = b.create_group(&data.name);
    g.set_attr("atomic_weight_ratio", AttrValue::F64(data.atomic_weight_ratio));
    g.set_attr("energy_max", AttrValue::F64(data.energy_max));
    g.set_attr("nuclides", AttrValue::AsciiStringArray(data.nuclides.clone()));
    let mut kts = g.create_group("kTs");
    kts.create_dataset(&data.temperature).with_f64_data(&[data.kt_ev]).with_shape(&[]);
    g.add_group(kts.finish());

    let mut t = g.create_group(&data.temperature);
    if let Some(elastic) = &data.elastic {
        write_elastic(&mut t, elastic);
    }
    let mut rx = t.create_group("inelastic");
    data.inelastic_xs.write(&mut rx, "xs");
    let mut d = rx.create_group("distribution");
    match &data.inelastic {
        Inelastic::Discrete { energy_out, mu_out, shape, skewed } => {
            d.set_attr("type", ascii("incoherent_inelastic_discrete"));
            d.create_dataset("energy_out").with_shape(&shape[..2]).with_f64_data(energy_out);
            d.create_dataset("mu_out").with_shape(shape).with_f64_data(mu_out);
            d.create_dataset("skewed")
                .with_enum_u8_data(bool_type(), &[u8::from(*skewed)])
                .with_shape(&[]);
        }
        Inelastic::Continuous(table) => {
            // The correlated layout under another type name.
            d.set_attr("type", ascii("incoherent_inelastic"));
            match table.write(&mut d, TabulatedLaw::Correlated) {
                Ok(()) => {}
                Err(e) => return Err(e),
            }
        }
    }
    rx.add_group(d.finish());
    t.add_group(rx.finish());
    g.add_group(t.finish());
    b.add_group(g.finish());

    let bytes = match crate::hdf5::two_row_attr::finish(b) {
        Ok(bytes) => bytes,
        Err(e) => return Err(e),
    };
    std::fs::write(path, bytes).map_err(|e| NjoyError::Hdf5(format!("writing thermal HDF5: {e}")))
}

/// `_THERMAL_NAMES` (`thermal.py`).
const THERMAL_NAMES: &[(&str, &[&str])] = &[
    ("c_Ag", &["ag"]),
    ("c_Al27", &["al", "al27", "al-27", "13-al- 27"]),
    ("c_Al_in_Al2O3", &["asap00", "asap", "al(al2o3)"]),
    ("c_Al_in_Y3Al5O12", &["al(y3al5o1", "alyag"]),
    ("c_Au", &["au"]),
    ("c_Be", &["be", "be-metal", "be-met", "be00", "be-metal", "be metal", "4-be", "4-be-"]),
    ("c_BeO", &["beo"]),
    ("c_Be_distinct", &["besd", "be+sd"]),
    ("c_Be_in_BeO", &["bebeo", "be-beo", "be-o", "be/o", "bbeo00", "be(beo)", "be_beo"]),
    ("c_Be_in_Be2C", &["bebe2c", "be(be2c)"]),
    ("c_Be_in_BeF2", &["bebef2", "be in bef2"]),
    ("c_Be_in_FLiBe", &["beflib", "be(flibe)"]),
    ("c_Bi", &["83-bi-", "bi"]),
    ("c_Bi_in_Ge3Bi4O12", &["bi(ge3bi4o", "bigbo"]),
    ("c_C6H6", &["benz", "c6h6", "benzine"]),
    ("c_C_in_Be2C", &["cbe2c", "c(be2c)"]),
    ("c_C_in_C19H16_liquid", &["c(c19h16)l", "c19liq"]),
    ("c_C_in_C19H16_solid", &["c(c19h16)s", "c19sol"]),
    ("c_C_in_C2H6O_liquid", &["c(c2h6o)l", "ethliq"]),
    ("c_C_in_C2H6O_solid", &["c(c2h6o)s", "ethsol"]),
    ("c_C_in_C5O2H8", &["clucit", "c(lucite)"]),
    ("c_C_in_C6H6_liquid", &["c(c6h6)l", "benzlq"]),
    ("c_C_in_C6H6_solid", &["c(c6h6)s", "benzsl"]),
    ("c_C_in_C7H8_liquid", &["c(c7h8)l", "tolliq"]),
    ("c_C_in_C7H8_solid", &["c(c7h8)s", "tolsol"]),
    ("c_C_in_C8H8", &["cc8h8", "c(polystyr"]),
    ("c_C_in_C8H10_liquid", &["c(m-c8h10)l", "xylliq"]),
    ("c_C_in_C8H10_solid", &["c(m-c8h10)s", "xylsol"]),
    ("c_C_in_C9H12_liquid", &["c(c9h12)l", "mesliq"]),
    ("c_C_in_C9H12_solid", &["c(c9h12)s", "messol"]),
    ("c_C_in_CF2", &["ccf2", "c(teflon)"]),
    ("c_C_in_CH2", &["c(c2h4)n r", "cch2"]),
    ("c_C_in_CH4_liquid", &["c(ch4)l", "cch4lq"]),
    ("c_C_in_CH4_solid", &["c(ch4)s", "cch4sl"]),
    ("c_C_in_Diamond", &["c(c-diamon", "cdiam"]),
    ("c_C_in_SiC", &["csic", "c-sic", "c(3c-sic)", "c_sic"]),
    ("c_C_in_UC_100p", &["cuc100", "cinuc_100p"]),
    ("c_C_in_UC_10p", &["cuc10", "cinuc_10p"]),
    ("c_C_in_UC_5p", &["cuc5", "cinuc_5p"]),
    ("c_C_in_UC", &["cinuc", "cinuc_nat"]),
    ("c_C_in_UC_HALEU", &["cuchal", "cinuc_haleu"]),
    ("c_C_in_UC_HEU", &["cucheu", "cinuc_heu"]),
    ("c_C_in_ZrC", &["czrc", "c(zrc)"]),
    ("c_Ca", &["ca"]),
    ("c_Ca_in_CaH2", &["cah", "cah00", "cacah2", "ca(cah2)", "ca_cah2"]),
    ("c_Ca_in_CaO2H2", &["ca(caoh2)", "cacaoh"]),
    ("c_Cr", &["cr"]),
    ("c_Cu", &["cu"]),
    ("c_D_in_7LiD", &["dlid", "d(7lid)"]),
    ("c_D_in_D2O", &["dd2o", "d-d2o", "hwtr", "hw", "dhw00", "d(d2o)"]),
    ("c_D_in_D2O_solid", &["dice"]),
    ("c_D_in_MgD2", &["d(mgd2)", "dmgd2"]),
    ("c_F_in_Be2", &["fbef2", "f in bef2"]),
    ("c_F_in_CF2", &["fcf2", "f(teflon)"]),
    ("c_F_in_FLiBe", &["fflibe", "f(flibe)"]),
    ("c_F_in_HF", &["f_hf"]),
    ("c_F_in_LiF", &["f(lif)", "flif"]),
    ("c_F_in_MgF2", &["fmgf2", "f in mgf2"]),
    ("c_Fe56", &["fe", "fe56", "fe-56", "26-fe- 56"]),
    ("c_Fe_in_Fe_alpha", &["fe(fe-alph", "fealph"]),
    ("c_Fe_in_Fe_gamma", &["fe(fe-gamm", "fegamm"]),
    ("c_Ga_in_GaN", &["ga(gan)", "gagan"]),
    ("c_Ga_in_GaSe", &["ga(gase)", "gagase"]),
    ("c_Ge", &["ge"]),
    ("c_Ge_in_Ge3Bi4O12", &["ge(ge3bi4o", "gegbo"]),
    ("c_Ge_in_GeTe", &["ge(gete)", "gegete"]),
    ("c_Graphite", &["graph", "grph", "gr", "gr00", "graphite"]),
    ("c_Graphite_10p", &["grph10", "10p graphit"]),
    ("c_Graphite_20p", &["grph20", "20 graphite"]),
    ("c_Graphite_30p", &["grph30", "30p graphit"]),
    ("c_Graphite_distinct", &["grphsd", "grph+sd"]),
    ("c_H_in_7LiH", &["hlih", "h(7lih)"]),
    ("c_H_in_C5O2H8", &["lucite", "c5o2h8", "h-luci", "h(lucite)"]),
    ("c_H_in_C8H8", &["hc8h8", "h(polystyr"]),
    ("c_H_in_CaH2", &["hcah2", "hca00", "h(cah2)"]),
    ("c_H_in_CaO2H2", &["h(caoh2)", "hcaoh"]),
    ("c_H1_in_CaH2", &["h1cah2", "h1_cah2"]),
    ("c_H2_in_CaH2", &["h2cah2", "h2_cah2"]),
    ("c_H_in_C19H16_liquid", &["h(c19h16)l", "h19liq"]),
    ("c_H_in_C19H16_solid", &["h(c19h16)s", "h19sol"]),
    ("c_H_in_C2H6O_liquid", &["h(c2h6o)l", "hetliq"]),
    ("c_H_in_C2H6O_solid", &["h(c2h6o)s", "hetsol"]),
    ("c_H_in_C6H6_liquid", &["h(c6h6)l", "hbzliq"]),
    ("c_H_in_C6H6_solid", &["h(c6h6)s", "hbzsol"]),
    ("c_H_in_C7H8_liquid", &["h(c7h8)l", "htlliq"]),
    ("c_H_in_C7H8_solid", &["h(c7h8)s", "htlsol"]),
    ("c_H_in_C8H10_liquid", &["h(m-c8h10)l", "hxyliq"]),
    ("c_H_in_C8H10_solid", &["h(m-c8h10)s", "hxysol"]),
    ("c_H_in_C9H12_liquid", &["h(c9h12)l", "hmsliq"]),
    ("c_H_in_C9H12_solid", &["h(c9h12)s", "hmssol"]),
    ("c_H_in_CH2", &["hch2", "poly", "pol", "h-poly", "pol00", "h(ch2)", "h(c2h4)n r"]),
    ("c_H_in_CH4_liquid", &["lch4", "lmeth", "l-ch4", "h(ch4)l"]),
    ("c_H_in_CH4_solid", &["sch4", "smeth", "s-ch4", "h(ch4)s"]),
    ("c_H_in_CH4_solid_phase_II", &["sch4p2"]),
    ("c_H_in_H2O", &["hh2o", "h-h2o", "lwtr", "lw", "lw00", "h(h2o)"]),
    ("c_H_in_H2O_solid", &["hice", "h-ice", "ice00", "h(ice-ih)", "h(ice)"]),
    ("c_H_in_HF", &["hhf", "h(hf)", "h_hf"]),
    ("c_H_in_KOH", &["h(koh)", "hkoh"]),
    ("c_H_in_LiH", &["h(lih)", "hlih2"]),
    ("c_H_in_Mesitylene", &["mesi00", "mesi", "mesi-phii"]),
    ("c_H_in_MgH2", &["h(mgh2)", "hmgh2"]),
    ("c_H_in_MgOH2", &["h(mgoh2)", "hmgoh"]),
    ("c_H_in_NaMgH3", &["h(namgh3)", "hnamg"]),
    ("c_H_in_NaOH", &["h(naoh)", "hnaoh"]),
    ("c_H_in_ParaffinicOil", &["hparaf", "h(paraffin", "h(paraffini"]),
    ("c_H_in_SrH2", &["h(srh2)", "hsrh2"]),
    ("c_H_in_Toluene", &["tol00", "tol", "tolue-phii"]),
    ("c_H_in_UH3", &["huh3", "h(uh3)"]),
    ("c_H_in_YH2", &["hyh2", "h-yh2", "h(yh2)"]),
    ("c_H_in_ZrH", &["hzrh", "h-zrh", "h-zr", "h/zr", "hzr", "hzr00", "h(zrh)"]),
    ("c_H_in_ZrH2", &["hzrh2", "h(zrh2)", "h(zrh2) in"]),
    ("c_H_in_ZrHx", &["hzrhx", "h(zrhx)", "h(zrh15) i"]),
    ("c_I_in_NaI", &["i(nai)", "inai"]),
    ("c_K", &["k"]),
    ("c_K_in_KOH", &["k(koh)", "kkoh"]),
    ("c_Li_in_FLiBe", &["liflib", "li(flibe)"]),
    ("c_Li_in_7LiD", &["lilid", "7li(7lid)"]),
    ("c_Li_in_7LiH", &["lilih", "7li(7lih)"]),
    ("c_Li_in_LiF", &["li(lif)", "lilif"]),
    ("c_Li_in_LiH", &["li(lih)", "lilih2"]),
    ("c_Mg24", &["mg", "mg24", "mg00", "24-mg"]),
    ("c_Mg_in_MgD2", &["mg(mgd2)", "mgmgd2"]),
    ("c_Mg_in_MgF2", &["mgmgf2", "mg in mgf2"]),
    ("c_Mg_in_MgH2", &["mg(mgh2)", "mgmgh2"]),
    ("c_Mg_in_MgO", &["mgmgo", "mg in mgo"]),
    ("c_Mg_in_MgOH2", &["mg(mgoh2)", "mgoh2"]),
    ("c_Mg_in_NaMgH3", &["mg(namgh3)", "mgnamg"]),
    ("c_Mo", &["mo"]),
    ("c_N_in_GaN", &["n(gan)", "ngan"]),
    ("c_N_in_UN_100p", &["nun100", "n-un-100p"]),
    ("c_N_in_UN_10p", &["nun10", "n-un-10p"]),
    ("c_N_in_UN_5p", &["nun5", "n-un-5p"]),
    ("c_N_in_UN", &["n-un", "n(un)", "n(un)    l", "ninun"]),
    ("c_N_in_UN_HALEU", &["nunhal", "n-un-haleu"]),
    ("c_N_in_UN_HEU", &["nunheu", "n-un-heu"]),
    ("c_Na", &["na"]),
    ("c_Na_in_NaI", &["na(nai)", "nanai"]),
    ("c_Na_in_NaMgH3", &["na(namgh3)", "nanamg"]),
    ("c_Na_in_NaOH", &["na(naoh)", "nanaoh"]),
    ("c_Nb", &["nb"]),
    ("c_Ni", &["ni"]),
    ("c_O_in_Al2O3", &["osap00", "osap", "o(al2o3)"]),
    ("c_O_in_BeO", &["obeo", "o-beo", "o-be", "o/be", "obeo00", "o(beo)", "o_beo"]),
    ("c_O_in_C2H6O_liquid", &["o(c2h6o)l", "oetliq"]),
    ("c_O_in_C2H6O_solid", &["o(c2h6o)s", "oetsol"]),
    ("c_O_in_C5O2H8", &["olucit", "o(lucite)"]),
    ("c_O_in_CaO2H2", &["o(caoh2)", "ocaoh"]),
    ("c_O_in_D2O", &["od2o", "o-d2o", "ohw00", "o(d2o)"]),
    ("c_O_in_H2O", &["o(h2o)", "oh2o"]),
    ("c_O_in_H2O_solid", &["oice", "o-ice", "o(ice-ih)"]),
    ("c_O_in_Ge3Bi4O12", &["o(ge3bi4o1", "ogbo"]),
    ("c_O_in_KOH", &["o(koh)", "okoh"]),
    ("c_O_in_MgO", &["omgo", "o in mgo"]),
    ("c_O_in_MgOH2", &["o(mgoh2)", "omgoh"]),
    ("c_O_in_NaOH", &["o(naoh)", "onaoh"]),
    ("c_O_in_PuO2", &["opuo2", "o in puo2"]),
    ("c_O_in_SiO2_alpha", &["osio2a", "o_sio2a"]),
    ("c_O_in_UO2_100p", &["ouo200", "o-uo2-100p"]),
    ("c_O_in_UO2_10p", &["ouo210", "oinuo2-10p"]),
    ("c_O_in_UO2_5p", &["ouo25", "oinuo2-5p"]),
    ("c_O_in_UO2", &["ouo2", "o-uo2", "o2-u", "o2/u", "ouo200", "o(uo2)"]),
    ("c_O_in_UO2_HALEU", &["ouo2hl", "ouo2-haleu"]),
    ("c_O_in_UO2_HEU", &["ouo2he", "o_uo2-heu"]),
    ("c_O_in_Y3Al5O12", &["o(y3al5o12", "oyag"]),
    ("c_ortho_D", &["orthod", "orthoD", "dortho", "od200", "ortod", "ortho-d"]),
    ("c_ortho_H", &["orthoh", "orthoH", "hortho", "oh200", "ortoh", "ortho-h"]),
    ("c_para_D", &["parad", "paraD", "dpara", "pd200", "para-d"]),
    ("c_para_H", &["parah", "paraH", "hpara", "ph200", "para-h"]),
    ("c_Pb", &["pb"]),
    ("c_Pd", &["pd"]),
    ("c_Pt", &["pt"]),
    ("c_Pu_in_PuO2", &["puo2", "pu in puo2"]),
    ("c_Si28", &["si00", "sili", "si"]),
    ("c_Si_in_SiC", &["sisic", "si-sic", "si(3c-sic)", "si_sic"]),
    ("c_Si_in_SiO2_alpha", &["si_o2a", "si_sio2a"]),
    ("c_SiO2_alpha", &["sio2", "sio2a", "sio2alpha", "sio2-a"]),
    ("c_SiO2_beta", &["sio2b", "sio2beta", "sio2-b"]),
    ("c_S_in_ZnS", &["s(zns-spha", "szns"]),
    ("c_Se_in_GaSe", &["se(gase)", "segase"]),
    ("c_Sn", &["sn"]),
    ("c_Sr_in_SrH2", &["sr(srh2)", "srsrh2"]),
    ("c_Te_in_GeTe", &["te(gete)", "tegete"]),
    ("c_Ti", &["ti"]),
    ("c_U_metal_100p", &["u-100p"]),
    ("c_U_metal_10p", &["u-10p"]),
    ("c_U_metal_5p", &["u-5p"]),
    ("c_U_metal", &["umetal", "u-metal"]),
    ("c_U_metal_HALEU", &["uhaleu", "u-haleu"]),
    ("c_U_metal_HEU", &["u-heu"]),
    ("c_U_in_UC_100p", &["uc-100", "uinuc_100p"]),
    ("c_U_in_UC_10p", &["uc-10", "uinuc_10p"]),
    ("c_U_in_UC_5p", &["uc-5", "uinuc_5p"]),
    ("c_U_in_UC", &["uc-nat", "uinuc_nat"]),
    ("c_U_in_UC_HALEU", &["uc-hal", "uinuc_haleu"]),
    ("c_U_in_UC_HEU", &["uc-heu", "uinuc_heu"]),
    ("c_U_in_UN_100p", &["un-100", "u-un-100p"]),
    ("c_U_in_UN_10p", &["un-10", "u-un-10p"]),
    ("c_U_in_UN_5p", &["un-5", "u-un-5p"]),
    ("c_U_in_UN", &["u-un", "u(un)", "u(un)    l", "uinun"]),
    ("c_U_in_UN_HALEU", &["un-hal", "u-un-haleu"]),
    ("c_U_in_UN_HEU", &["un-heu", "u-un-heu"]),
    ("c_U_in_UO2_100p", &["uo2100", "uuo2-100p"]),
    ("c_U_in_UO2_10p", &["uo2-10", "uuo2-10p"]),
    ("c_U_in_UO2_5p", &["uo2-5", "uuo2-5p"]),
    ("c_U_in_UO2", &["uuo2", "u-uo2", "u-o2", "u/o2", "uuo200", "u(uo2)"]),
    ("c_U_in_UO2_HALEU", &["uo2hal", "uuo2-haleu"]),
    ("c_U_in_UO2_HEU", &["uo2heu", "u_uo2-heu"]),
    ("c_V", &["v"]),
    ("c_W", &["w"]),
    ("c_Y_in_Y3Al5O12", &["y(y3al5o12", "yyag"]),
    ("c_Y_in_YH2", &["yyh2", "y-yh2", "y(yh2)"]),
    ("c_Zn", &["zn"]),
    ("c_Zn_in_ZnS", &["zn(zns-sph", "znzns"]),
    ("c_Zr", &["zr"]),
    ("c_Zr_in_ZrC", &["zrzrc", "zr(zrc)"]),
    ("c_Zr_in_ZrH", &["zrzrh", "zr-zrh", "zr-h", "zr/h", "zr(zrh)"]),
    ("c_Zr_in_ZrH2", &["zrzrh2", "zr(zrh2)", "zr(zrh2) i"]),
    ("c_Zr_in_ZrHx", &["zrzrhx", "zr(zrhx)", "zr(zrh15)"]),
];

/// The names in `NATURAL_ABUNDANCE` (`data.py`), in its order.
const NATURAL_ISOTOPES: &[&str] = &[
    "H1", "H2",
    "He3", "He4",
    "Li6", "Li7",
    "Be9",
    "B10", "B11",
    "C12", "C13",
    "N14", "N15",
    "O16", "O17", "O18",
    "F19",
    "Ne20", "Ne21", "Ne22",
    "Na23",
    "Mg24", "Mg25", "Mg26",
    "Al27",
    "Si28", "Si29", "Si30",
    "P31",
    "S32", "S33", "S34", "S36",
    "Cl35", "Cl37",
    "Ar36", "Ar38", "Ar40",
    "K39", "K40", "K41",
    "Ca40", "Ca42", "Ca43", "Ca44", "Ca46", "Ca48",
    "Sc45",
    "Ti46", "Ti47", "Ti48", "Ti49", "Ti50",
    "V50", "V51",
    "Cr50", "Cr52", "Cr53", "Cr54",
    "Mn55",
    "Fe54", "Fe56", "Fe57", "Fe58",
    "Co59",
    "Ni58", "Ni60", "Ni61", "Ni62", "Ni64",
    "Cu63", "Cu65",
    "Zn64", "Zn66", "Zn67", "Zn68", "Zn70",
    "Ga69", "Ga71",
    "Ge70", "Ge72", "Ge73", "Ge74", "Ge76",
    "As75",
    "Se74", "Se76", "Se77", "Se78", "Se80", "Se82",
    "Br79", "Br81",
    "Kr78", "Kr80", "Kr82", "Kr83", "Kr84", "Kr86",
    "Rb85", "Rb87",
    "Sr84", "Sr86", "Sr87", "Sr88",
    "Y89",
    "Zr90", "Zr91", "Zr92", "Zr94", "Zr96",
    "Nb93",
    "Mo92", "Mo94", "Mo95", "Mo96", "Mo97", "Mo98", "Mo100",
    "Ru96", "Ru98", "Ru99", "Ru100", "Ru101", "Ru102", "Ru104",
    "Rh103",
    "Pd102", "Pd104", "Pd105", "Pd106", "Pd108", "Pd110",
    "Ag107", "Ag109",
    "Cd106", "Cd108", "Cd110", "Cd111", "Cd112", "Cd113", "Cd114", "Cd116",
    "In113", "In115",
    "Sn112", "Sn114", "Sn115", "Sn116", "Sn117", "Sn118", "Sn119", "Sn120", "Sn122", "Sn124",
    "Sb121", "Sb123",
    "Te120", "Te122", "Te123", "Te124", "Te125", "Te126", "Te128", "Te130",
    "I127",
    "Xe124", "Xe126", "Xe128", "Xe129", "Xe130", "Xe131", "Xe132", "Xe134", "Xe136",
    "Cs133",
    "Ba130", "Ba132", "Ba134", "Ba135", "Ba136", "Ba137", "Ba138",
    "La138", "La139",
    "Ce136", "Ce138", "Ce140", "Ce142",
    "Pr141",
    "Nd142", "Nd143", "Nd144", "Nd145", "Nd146", "Nd148", "Nd150",
    "Sm144", "Sm147", "Sm148", "Sm149", "Sm150", "Sm152", "Sm154",
    "Eu151", "Eu153",
    "Gd152", "Gd154", "Gd155", "Gd156", "Gd157", "Gd158", "Gd160",
    "Tb159",
    "Dy156", "Dy158", "Dy160", "Dy161", "Dy162", "Dy163", "Dy164",
    "Ho165",
    "Er162", "Er164", "Er166", "Er167", "Er168", "Er170",
    "Tm169",
    "Yb168", "Yb170", "Yb171", "Yb172", "Yb173", "Yb174", "Yb176",
    "Lu175", "Lu176",
    "Hf174", "Hf176", "Hf177", "Hf178", "Hf179", "Hf180",
    "Ta180_m1", "Ta181",
    "W180", "W182", "W183", "W184", "W186",
    "Re185", "Re187",
    "Os184", "Os186", "Os187", "Os188", "Os189", "Os190", "Os192",
    "Ir191", "Ir193",
    "Pt190", "Pt192", "Pt194", "Pt195", "Pt196", "Pt198",
    "Au197",
    "Hg196", "Hg198", "Hg199", "Hg200", "Hg201", "Hg202", "Hg204",
    "Tl203", "Tl205",
    "Pb204", "Pb206", "Pb207", "Pb208",
    "Bi209",
    "Th230", "Th232",
    "Pa231",
    "U234", "U235", "U238",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_isotopes_follow_upstream() {
        assert_eq!(thermal_name("hh2o").as_deref(), Some("c_H_in_H2O"));
        assert_eq!(thermal_name("al27").as_deref(), Some("c_Al27"));
        assert_eq!(thermal_name("no_such_table"), None);
        assert_eq!(natural_isotope_names("Al"), ["Al27"]);
        assert_eq!(natural_isotope_names("B"), ["B10", "B11"]);
    }
}
