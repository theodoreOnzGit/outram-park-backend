// SPDX-License-Identifier: AGPL-3.0-only

//! **A nuclide read from an OpenMC-format neutron `.h5`** — GitHub #303.
//!
//! [`Nuclide::from_hdf5`] converts what
//! [`njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide`] returns into a
//! transport [`Nuclide`], beside [`Nuclide::from_ace`] and
//! [`Nuclide::from_tape`].
//!
//! # Same internals as the ACE route, not a parallel copy
//!
//! An OpenMC library built from NJOY's ACE
//! (`IncidentNeutron.from_ace(...).export_to_hdf5(...)`) carries the ACE
//! table's own arrays: MT=2 is ESZ's elastic and every other reaction is its
//! SIG block from its threshold. The total is summed from those by
//! [`ace_cross_sections`], as OpenMC sums it; ~~MT=1 is ESZ's total~~ (neither
//! is read since 2026-12-22, gh:#2150). So the file is first re-cast
//! as the decoded ACE table, [`CeNeutronAce`], and its cross sections are then
//! built by [`ace_cross_sections`], **the function `from_ace` itself calls**:
//! one rule for which MTs are sampled as channels, one rule for a missing
//! absorption lump, one for partial fission. Nothing about the cross sections
//! is re-derived here, so an `.h5` whose arrays are the ACE table's reproduces
//! `from_ace`'s cross sections bit for bit by construction (a `f64` survives
//! the HDF5 round trip exactly), and the test that checks it is a check on the
//! plumbing, not on a second implementation.
//!
//! # What is decoded, and what is still REFUSED
//!
//! Decoded (2026-11-18, GitHub #303), each mapped onto what `from_ace` builds
//! (see [`super::hdf5_laws`] for the table and the citations): `level`,
//! `watt` / `maxwell` / `evaporation`, `continuous`, `kalbach-mann`,
//! `correlated`, `nbody`, `LNW` chains (several distributions with an
//! applicability), the MT=5 energy-dependent yield, unresolved-resonance
//! probability tables (`urr/<T>`), delayed-neutron groups, a polynomial
//! `total_nu`, and the `0K` elastic of a two-temperature library (DBRC).
//!
//! Still **refused by name**, never approximated, because a secondary law that
//! is skipped is a reaction whose neutrons are wrong while every cross section
//! is right:
//!
//! - a `madland-nix` law (ACE has none, so there is no route to be identical
//!   to) and any law the reader returns as `Undecoded`;
//! - a fissile nuclide without `total_nu`;
//! - a file whose URR group is named in `urr_temperatures` but not read.
//!
//! Not converted here: thermal scattering (`c_H_in_H2O.h5` is a separate
//! `thermal` file with its own layout; a `Nuclide` takes its S(a,b) from
//! `ThermalScattering`), photon production, and a second *transport*
//! temperature (the nearest-temperature choice is the caller's: pass the label
//! to [`njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide_selected`]).

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use super::hdf5_laws::{delayed_data, secondary_laws};
use super::{
    ace_cross_sections, Nuclide, OtherChannel, SectionIndex, SpeedTier,
    XsSource, DBRC_DEFAULT_E_MAX_EV, DBRC_GRID_MAX_EV,
};
use super::nubar_for;
use njoy_outram_park_fork::MtReaction;
use njoy_outram_park_fork::acer::angular::{ElasticAngular, EnergyAngular};
use njoy_outram_park_fork::acer::ce_decode::{
    AceReaction, CeNeutronAce, ALWAYS_REDUNDANT_MTS, PARTIAL_FISSION_MTS,
};
use njoy_outram_park_fork::endf::records::{Cont, Tab1};
use njoy_outram_park_fork::hdf5::nuclide_laws::Tabulated1D;
use njoy_outram_park_fork::hdf5::nuclide_read::{ReadDistribution, ReadNuclide};
use njoy_outram_park_fork::nuclear_data::secondary::NuBar;
use njoy_outram_park_fork::purr::UrrProbabilityTables;
use njoy_outram_park_fork::NjoyError;

fn refuse(msg: String) -> NjoyError {
    NjoyError::Hdf5(msg)
}

/// A `Tabulated1D` as the ENDF-shaped `Tab1` the fission-spectrum laws hold.
pub(super) fn tab1(t: &Tabulated1D) -> Tab1 {
    let n = t.x.len();
    let interp: Vec<(u32, u32)> = if t.breakpoints.is_empty() {
        vec![(n as u32, 2)]
    } else {
        t.breakpoints
            .iter()
            .zip(&t.interpolation)
            .map(|(&b, &i)| (b as u32, i as u32))
            .collect()
    };
    Tab1 {
        head: Cont {
            c1: 0.0,
            c2: 0.0,
            l1: 0,
            l2: 0,
            n1: interp.len() as i32,
            n2: n as i32,
        },
        interp,
        pairs: t.x.iter().copied().zip(t.y.iter().copied()).collect(),
    }
}

/// An angle table as the ACE-shaped [`ElasticAngular`] the kernels sample.
///
/// A table that is `mu = [-1, 1]`, `p = [1/2, 1/2]` is how OpenMC spells
/// isotropic (`AngleDistribution.from_ace` writes it for ACE's `LOC = 0`), and
/// becomes the empty cosine grid that `EnergyAngular` spells it with, so the
/// isotropic fast path is taken exactly as on the ACE route.
pub(super) fn elastic_angular(
    mt: i32,
    d: &ReadDistribution,
    centre_of_mass: bool,
) -> Result<Option<ElasticAngular>, NjoyError> {
    let ReadDistribution::Uncorrelated {
        angle: Some(angle),
        angle_cdf,
        ..
    } = d
    else {
        return Ok(None);
    };
    let mut energies = Vec::with_capacity(angle.energy.len());
    for (i, &e_ev) in angle.energy.iter().enumerate() {
        let (mu, p) = (&angle.mu[i], &angle.p[i]);
        let iso = mu.as_slice() == [-1.0, 1.0] && p.as_slice() == [0.5, 0.5];
        let histogram = angle.interpolation.get(i).copied() == Some(1);
        if iso {
            energies.push(EnergyAngular {
                e_mev: e_ev / 1.0e6,
                cosines: Vec::new(),
                pdf: Vec::new(),
                cdf: Vec::new(),
                histogram: false,
            });
            continue;
        }
        let Some(cdf) = angle_cdf.get(i) else {
            return Err(refuse(format!("MT={mt}: an angle table without its cumulative row")));
        };
        let (pdf, cdf) = super::hdf5_laws::normalised_cosine(p, cdf);
        energies.push(EnergyAngular {
            e_mev: e_ev / 1.0e6,
            cosines: mu.clone(),
            pdf,
            cdf,
            histogram,
        });
    }
    Ok(Some(ElasticAngular {
        energies,
        lct: if centre_of_mass { 2 } else { 1 },
    }))
}

/// Whether a reaction of an `.h5` file is a derived number and not a channel.
///
/// OpenMC leaves every reaction flagged `redundant` out of its sums
/// (`Nuclide::create_derived`, `src/nuclide.cpp`: `if (rx->redundant_)
/// continue;`). The flagged **sums of real channels** (MT=4, 16, 18, 103..107)
/// are kept, because the builder applies its own rule to them and needs MT=4
/// for a probability table. Every other flagged reaction is dropped: the
/// official ENDF/B-VIII.0 library carries MT=901 (damage energy, eV b), and
/// summing it made H-1's total 5.5e7 b at 0.0253 eV (found 2026-12-23).
fn is_derived_quantity(mt: i32, redundant: bool) -> bool {
    redundant && !matches!(mt, 4 | 16 | 18 | 103..=107)
}

/// The derived numbers on the primary temperature's grid, for the tallies.
fn derived_xs(read: &ReadNuclide) -> alloc::sync::Arc<Vec<(i32, Vec<(f64, f64)>)>> {
    let Some(energy) = read.any_energy() else {
        return Default::default();
    };
    alloc::sync::Arc::new(
        read.reactions
            .values()
            .filter(|r| is_derived_quantity(r.mt, r.redundant))
            .map(|r| (r.mt, energy.iter().copied().skip(r.threshold_idx).zip(r.xs.iter().copied()).collect()))
            .collect(),
    )
}

/// The table `CeNeutronAce` the rest of `outram-mc-libs` already reads, from
/// the `.h5`'s arrays.
fn as_decoded_ace(read: &ReadNuclide) -> Result<CeNeutronAce, NjoyError> {
    // The temperature the cross sections were read at (`read_nuclide_selected`'s
    // `primary`); a single-temperature file has just the one.
    let label = if read.primary_temperature.is_empty() {
        read.kts.keys().next().cloned().unwrap_or_default()
    } else {
        read.primary_temperature.clone()
    };
    let energy = read
        .any_energy()
        .cloned()
        .ok_or_else(|| refuse(format!("{} carries no energy grid", read.name)))?;
    let n = energy.len();
    let on_grid = |mt: i32| read.reactions.get(&mt).map(|r| r.xs_on_grid(n));
    let elastic = on_grid(2)
        .ok_or_else(|| refuse(format!("{}: no MT=2 (elastic) reaction", read.name)))?;
    let absorption = on_grid(101).unwrap_or_else(|| vec![0.0; n]);
    let reactions: Vec<AceReaction> = read
        .reactions
        .values()
        .filter(|r| r.mt != 1 && r.mt != 2 && !ALWAYS_REDUNDANT_MTS.contains(&r.mt))
        .filter(|r| !is_derived_quantity(r.mt, r.redundant))
        .map(|r| AceReaction {
            mt: r.mt,
            q_value: r.q_value,
            // TYR carries only the frame sign and the fission flag here; the
            // multiplicities are not read by the cross-section builder.
            ty: if PARTIAL_FISSION_MTS.contains(&r.mt) || r.mt == 18 {
                19
            } else if r.center_of_mass {
                -1
            } else {
                1
            },
            threshold_index: r.threshold_idx,
            xs: r.xs.clone(),
        })
        .collect();
    let kt_ev = read.kts.get(&label).or_else(|| read.kts.values().next()).copied().unwrap_or(0.0);
    Ok(CeNeutronAce {
        zaid: read.name.clone(),
        za: 1000 * read.z + read.a,
        awr: read.atomic_weight_ratio,
        kt_ev,
        energy,
        // Not read: [`ace_cross_sections`] sums the total, as OpenMC does.
        total: Vec::new(),
        absorption,
        elastic,
        heating: vec![0.0; n],
        reactions,
    })
}

/// ν̄ from `total_nu`.
fn nu_bar(read: &ReadNuclide) -> Result<Option<NuBar>, NjoyError> {
    let Some((kind, x, y)) = &read.total_nu else {
        return Ok(None);
    };
    if kind == "Polynomial" {
        // OpenMC's `Polynomial` is in eV already (`reaction.py:255`: the MeV
        // coefficients are scaled by `EV_PER_MEV**-i`), which is `NuBar::poly`'s
        // unit. `energy` / `nu_total` tabulate it on the grid `decode_nu_block`
        // uses (`ce_laws.rs`), for consumers that read the table.
        let c = x;
        let mut energy = Vec::new();
        let mut nu_total = Vec::new();
        let mut e = 1.0e-5_f64;
        while e <= 2.0e7 {
            energy.push(e);
            nu_total.push(c.iter().rev().fold(0.0, |acc, &ci| acc * e + ci));
            e *= 1.2;
        }
        return Ok(Some(NuBar {
            energy,
            nu_total,
            poly: Some(c.clone()),
            interp: Vec::new(),
        }));
    }
    let lin_lin = read.total_nu_regions.is_empty()
        || read.total_nu_regions == [(x.len() as i64, 2)];
    let interp = if lin_lin {
        Vec::new()
    } else {
        read.total_nu_regions
            .iter()
            .map(|&(b, i)| (b as u32, i as u32))
            .collect()
    };
    Ok(Some(NuBar {
        energy: x.clone(),
        nu_total: y.clone(),
        poly: None,
        interp,
    }))
}

impl Nuclide {
    /// Build a nuclide from an OpenMC-format neutron `.h5` already read with
    /// [`njoy_outram_park_fork::hdf5::nuclide_read::read_nuclide`].
    ///
    /// See the module docs for what is converted, why the cross sections are
    /// bit-identical to [`Self::from_ace`]'s on the same arrays, and the list
    /// of what is refused. The returned nuclide has DBRC attached by default
    /// where the file's elastic is at 0 K, exactly as [`Self::from_ace`] does.
    ///
    /// `name` is the transport name (`"U235"`), as for [`Self::from_ace`].
    ///
    /// # Errors
    ///
    /// [`NjoyError::Hdf5`] naming the first thing that cannot be converted
    /// faithfully: a refused law, URR tables, delayed products, a second
    /// temperature, a fissile nuclide without `total_nu`.
    pub fn from_hdf5(read: &ReadNuclide, name: &str) -> Result<Self, NjoyError> {
        let label = if read.primary_temperature.is_empty() {
            read.kts.keys().next().cloned().unwrap_or_default()
        } else {
            read.primary_temperature.clone()
        };
        let ace = as_decoded_ace(read)?;

        let laws = secondary_laws(read, &ace)?;
        let nu = match nu_bar(read)? {
            Some(nu) => nu,
            None if laws.fissile => {
                return Err(refuse(format!(
                    "{}: a fission reaction but no total_nu; the nuclide would fission \
                     and emit nothing",
                    read.name
                )))
            }
            None => nubar_for(name, false),
        };

        let (recon, mut inel) = ace_cross_sections(&ace);
        for level in &mut inel {
            if !level.continuum {
                let mt = level.mt.number();
                if let Some(rx) = read.reactions.get(&mt) {
                    if let Some(prod) = rx.products.iter().find(|p| p.particle == "neutron") {
                        if let Some(njoy_outram_park_fork::hdf5::nuclide_read::ReadDistribution::Uncorrelated {
                            energy: Some(njoy_outram_park_fork::hdf5::nuclide_laws::EnergyDist::Level {
                                threshold,
                                mass_ratio,
                            }),
                            ..
                        }) = prod.distributions.first()
                        {
                            level.level_params = Some((*threshold, *mass_ratio));
                        }
                    }
                }
            }
        }
        let other_channels: Vec<OtherChannel> = laws
            .other_raw
            .into_iter()
            .filter_map(|(mt, q, yield_, law)| {
                recon.section_index(MtReaction::from_any(mt)).map(|section| OtherChannel {
                    mt,
                    section,
                    q,
                    yield_,
                    law,
                })
            })
            .collect();

        // URR: `from_ace` reads the UNR block at `kT / k_B`; the file's `urr/<T>`
        // group is the same block (`urr.py:from_ace`).
        let urr = match read.urr.get(&label) {
            Some(t) => Some(UrrProbabilityTables::from_openmc_layout(
                &t.energy,
                &t.table,
                t.interpolation,
                t.inelastic_flag,
                t.absorption_flag,
                t.multiply_smooth,
                ace.kt_ev / 8.617_333_262e-5,
            )?),
            None if !read.urr_temperatures.is_empty() => {
                return Err(refuse(format!(
                    "{}: the file carries unresolved-resonance probability tables at {:?} \
                     but none for the temperature read ({label:?}); transporting it \
                     without them would silently drop self-shielding that the ACE route \
                     applies by default",
                    read.name, read.urr_temperatures
                )))
            }
            None => None,
        };

        Ok(Self {
            name: name.to_string(),
            awr: ace.awr,
            nu,
            chi: laws.chi,
            xs: XsSource::Pointwise {
                index: SectionIndex::new(&recon),
                grid: super::UnionGrid::new(&recon),
                cols: Default::default(),
                recon,
                inel,
                elastic_angular: laws.elastic,
                inelastic_angular: laws.inelastic_angular,
            },
            thermal: None,
            sab_binding: None,
            continuum: laws.continuum,
            target_at_rest: false,
            data_kt_ev: Some(ace.kt_ev),
            nu_frozen_at: None,
            chi_frozen_at: None,
            n2n_yield_one: false,
            delayed_spectra_ablated: false,
            other_channels,
            other_channels_ablated: false,
            urr,
            dbrc: None,
            elastic_0k: elastic_0k_from_hdf5(read),
            prompt_only: false,
            prompt_fission_angle: laws.prompt_fission_angle,
            prompt_fission_correlated: laws.prompt_fission_correlated,
            delayed: delayed_data(read)?,
            fission_release: fission_release(read),
            derived_xs: derived_xs(read),
            speed: SpeedTier::default(),
            multipole: None,
            other_temperatures: Vec::new(),
        }
        .with_dbrc(DBRC_DEFAULT_E_MAX_EV))
    }
}

/// The fission quantities the tallies read: `fission_rx_[0]`'s `Q` and prompt
/// yield, and the energy-release functions (`Nuclide::Nuclide`,
/// `src/nuclide.cpp`).
fn fission_release(read: &ReadNuclide) -> Option<alloc::sync::Arc<super::FissionRelease>> {
    // `fission_rx_` holds the non-redundant fission reactions: MT=18 is
    // redundant where the partials are given.
    let rx = [18, 19, 20, 21, 38].iter().find_map(|mt| read.reactions.get(mt).filter(|r| !r.redundant))?;
    let prompt_nu = rx
        .products
        .iter()
        .find(|p| p.particle == "neutron" && p.emission_mode != "delayed")
        .and_then(|p| p.yield_fn.clone());
    Some(alloc::sync::Arc::new(super::FissionRelease {
        q_reaction: rx.q_value,
        q_prompt: read.fission_q.0.clone(),
        q_recoverable: read.fission_q.1.clone(),
        fragments: read.fission_fragments_betas.0.clone(),
        betas: read.fission_fragments_betas.1.clone(),
        prompt_nu,
    }))
}

/// The 0 K elastic `(E, sigma)` pairs of a library read with its `0K`
/// temperature (the label `"0K"`: OpenMC writes no `kTs` entry for it) (`read_nuclide_selected(.., &["0K"])`), or empty.
///
/// The counterpart of `elastic_0k_from_ace`: that one takes the ESZ elastic of
/// a 0 K ACE table, this the `reaction_002/0K/xs` OpenMC wrote from the same
/// table, on the `energy/0K` grid. The cap at [`DBRC_GRID_MAX_EV`] is the same.
fn elastic_0k_from_hdf5(read: &ReadNuclide) -> Vec<(f64, f64)> {
    let Some(rx) = read.reactions.get(&2) else {
        return Vec::new();
    };
    let Some((label, (xs, thr))) = rx
        .other_temperature_xs
        .iter()
        .find(|(l, _)| l.strip_suffix('K').and_then(|t| t.parse::<f64>().ok()) == Some(0.0))
    else {
        return Vec::new();
    };
    let Some(grid) = read.energy.get(label) else {
        return Vec::new();
    };
    grid[*thr..]
        .iter()
        .copied()
        .zip(xs.iter().copied())
        .filter(|&(e, _)| e <= DBRC_GRID_MAX_EV)
        .collect()
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_redundant_damage_number_is_not_a_channel() {
        assert!(is_derived_quantity(901, true));
        assert!(is_derived_quantity(301, true));
        for mt in [4, 16, 18, 103, 107] {
            assert!(!is_derived_quantity(mt, true), "MT={mt} is kept");
        }
        assert!(!is_derived_quantity(102, false));
    }

    fn lin(x: &[f64], y: &[f64]) -> Tabulated1D {
        Tabulated1D::lin_lin(x.to_vec(), y.to_vec()).unwrap()
    }

    /// `tab1` keeps the points and states a single lin-lin region when the file
    /// gave none.
    #[test]
    fn a_tabulated_function_becomes_an_endf_tab1() {
        let t = lin(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]);
        let r = tab1(&t);
        assert_eq!(r.pairs, vec![(1.0, 4.0), (2.0, 5.0), (3.0, 6.0)]);
        assert_eq!(r.interp, vec![(3, 2)]);
    }
}
