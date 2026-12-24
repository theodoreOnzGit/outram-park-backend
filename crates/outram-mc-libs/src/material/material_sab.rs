//! **S(α,β) associated with a material, as OpenMC does** (GitHub #462).
//!
//! OpenMC lists a material's thermal scattering tables on the material
//! (`Material::thermal_tables_`, each an `index_nuclide`, an `index_table`
//! and a `fraction`; applied per nuclide in `Material::calculate_neutron_xs`,
//! `src/material.cpp:847-885`, and mixed by `sab_frac` in
//! `Nuclide::calculate_sab_xs`, `src/nuclide.cpp:838-860`). This crate hangs
//! the law on the [`Nuclide`] instead ([`Nuclide::with_thermal_scattering`]),
//! so every material that references that nuclide index gets it.
//!
//! [`assign_material_sab`] takes OpenMC's per-material association and
//! lowers it onto the nuclide array the transport kernels read:
//!
//! - a material that names an S(α,β) table for a nuclide gets its own bound
//!   copy of that nuclide (one copy per `(nuclide, table, fraction)`, shared by
//!   every material that names the same three), at the component's full atom
//!   density;
//! - a material that names none keeps the original, unbound entry;
//! - the copy carries `fraction` as OpenMC's `sab_frac`, and draws its
//!   unresolved-resonance variate at the original's position, so it is the
//!   same nuclide to the random streams.
//!
//! ~~`fraction < 1` splits the component into bound and free entries,
//! equivalent to upstream in distribution but not bit-identical.~~
//! **CORRECTED 2026-12-24** (gh:#2201, OpenMC's `salphabeta` regression deck):
//! the split drew different random numbers, and the copy's new position also
//! changed the URR variate of zirconium.
//!
//! NEW WORK in the sense of the code (a lowering), a port in the sense of the
//! semantics.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::material::material::{Material, NuclideComponent};
use crate::material::nuclide::Nuclide;
use crate::material::thermal::ThermalScattering;

/// One entry of a material's thermal-table list: OpenMC's
/// `ThermalTable { index_table, index_nuclide, fraction }`
/// (`include/openmc/material.h`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialSab {
    /// Index of the material in the material array.
    pub material: usize,
    /// Index of the nuclide in the nuclide array (the one the material's
    /// component references).
    pub nuclide: usize,
    /// Index of the table in the `tables` slice passed to
    /// [`assign_material_sab`].
    pub table: usize,
    /// Fraction of that nuclide's atoms that are bound, in `(0, 1]`
    /// (OpenMC's `fraction`, default 1).
    pub fraction: f64,
}

impl MaterialSab {
    /// OpenMC's `<thermal_scattering>` list for the common case "every
    /// material that contains `nuclide` names `table`, at fraction 1, except
    /// the materials in `except`" (GitHub #462). It is the explicit
    /// replacement for the old nuclide-level binding: the caller names the
    /// table and the exceptions, and the entries come back for
    /// [`assign_material_sab`], which refuses anything inconsistent.
    pub fn for_materials_containing(
        materials: &[Material],
        nuclide: usize,
        table: usize,
        except: &[usize],
    ) -> Vec<MaterialSab> {
        materials
            .iter()
            .enumerate()
            .filter(|(i, m)| {
                !except.contains(i) && m.components.iter().any(|c| c.nuclide_idx == nuclide)
            })
            .map(|(i, _)| MaterialSab { material: i, nuclide, table, fraction: 1.0 })
            .collect()
    }
}

/// Lower per-material S(α,β) associations onto the nuclide array (see the
/// module docs). Returns new material and nuclide arrays; the input nuclides
/// keep their indices, and bound copies are appended after them.
///
/// # Errors
///
/// - an index out of range;
/// - a fraction outside `(0, 1]`;
/// - a material that does not contain the named nuclide;
/// - a nuclide named here that already carries a law attached with
///   [`Nuclide::with_thermal_scattering`]: that is the shared-nuclide
///   association #462 is about, and mixing the two would be ambiguous;
/// - two entries for the same `(material, nuclide)`.
pub fn assign_material_sab(
    materials: &[Material],
    nuclides: &[Nuclide],
    tables: &[ThermalScattering],
    sab: &[MaterialSab],
) -> Result<(Vec<Material>, Vec<Nuclide>), String> {
    let mut out_mats = materials.to_vec();
    let mut out_nucs = nuclides.to_vec();
    // (nuclide, table, fraction) -> index of its bound copy.
    let mut copies: Vec<((usize, usize, u64), usize)> = Vec::new();
    for (k, s) in sab.iter().enumerate() {
        if s.material >= materials.len() || s.nuclide >= nuclides.len() || s.table >= tables.len()
        {
            return Err(format!("S(a,b) entry {k} has an index out of range: {s:?}"));
        }
        if !(s.fraction > 0.0 && s.fraction <= 1.0) {
            return Err(format!(
                "S(a,b) entry {k}: fraction {} is outside (0, 1]",
                s.fraction
            ));
        }
        if nuclides[s.nuclide].has_thermal_scattering() {
            return Err(format!(
                "S(a,b) entry {k}: nuclide {} already carries a thermal law attached \
                 with Nuclide::with_thermal_scattering, which every material sharing it \
                 would get (GitHub #462). Pass it unbound and associate the law here.",
                s.nuclide
            ));
        }
        if sab[..k]
            .iter()
            .any(|o| o.material == s.material && o.nuclide == s.nuclide)
        {
            return Err(format!(
                "S(a,b) entry {k}: material {} already has a table for nuclide {}",
                s.material, s.nuclide
            ));
        }
        let bound = match copies.iter().find(|(key, _)| *key == (s.nuclide, s.table, s.fraction.to_bits())) {
            Some((_, i)) => *i,
            None => {
                let i = out_nucs.len();
                // The one sanctioned binding site: a bound copy that only the
                // materials naming this (nuclide, table) pair reference.
                #[allow(deprecated)]
                let bound_copy = nuclides[s.nuclide]
                    .clone()
                    .with_thermal_scattering(tables[s.table].clone())
                    .bound_as(s.nuclide, s.fraction);
                out_nucs.push(bound_copy);
                copies.push(((s.nuclide, s.table, s.fraction.to_bits()), i));
                i
            }
        };
        let mat = &mut out_mats[s.material];
        let mut found = false;
        let mut split: Vec<NuclideComponent> = Vec::with_capacity(mat.components.len() + 1);
        for c in &mat.components {
            if c.nuclide_idx == s.nuclide {
                found = true;
                split.push(NuclideComponent::new(bound, c.atom_density));
            } else {
                split.push(c.clone());
            }
        }
        if !found {
            return Err(format!(
                "S(a,b) entry {k}: material {} ({}) has no component for nuclide {}",
                s.material, mat.name, s.nuclide
            ));
        }
        mat.components = split;
        // The bound copy scatters isotropically in the lab if the free one did.
        if mat.isotropic_in_lab.contains(&s.nuclide) {
            mat.isotropic_in_lab.push(bound);
        }
    }
    Ok((out_mats, out_nucs))
}

/// The three thermal laws of an HTR-10 pebble or core (GitHub #1581).
///
/// `c_in_sic` and `si_in_sic` are optional because a missing tape falls back
/// to free gas for that nuclide, as the drivers always did.
#[derive(Debug, Clone)]
pub struct Htr10SabLaws {
    /// C in crystalline graphite (buffer, PyC, matrix, shell, reflector).
    pub graphite: ThermalScattering,
    /// C in SiC (the SiC coating's carbon).
    pub c_in_sic: Option<ThermalScattering>,
    /// Si in SiC (the SiC coating's silicon).
    pub si_in_sic: Option<ThermalScattering>,
}

/// Per-material S(α,β) for the HTR-10 slot layout (GitHub #462, #1581).
///
/// The nuclide array holds every slot **free**; each law goes only to the
/// materials that reference its slot: the graphite carbon slots get
/// `graphite`, the SiC carbon slots `c_in_sic`, Si-28/29/30 `si_in_sic`. This
/// replaces the old nuclide-level binding of those slots
/// (`Nuclide::with_thermal_scattering`) with OpenMC's per-material
/// association. The slots stay where they are; bound copies are appended
/// after them ([`assign_material_sab`]), so the array grows and the URR
/// stream advances by the new length.
///
/// # Errors
///
/// Whatever [`assign_material_sab`] refuses, notably a slot that is already
/// bound in `nuclides`.
pub fn assign_htr10_sab(
    materials: &[Material],
    nuclides: &[Nuclide],
    layout: &crate::pebble_beds::htr10::Htr10Nuclides,
    laws: &Htr10SabLaws,
) -> Result<(Vec<Material>, Vec<Nuclide>), String> {
    let mut tables: Vec<ThermalScattering> = vec![laws.graphite.clone()];
    let mut entries: Vec<MaterialSab> = Vec::new();
    for s in layout.c_graphite.slots() {
        entries.extend(MaterialSab::for_materials_containing(materials, s, 0, &[]));
    }
    if let Some(t) = &laws.c_in_sic {
        let ti = tables.len();
        tables.push(t.clone());
        for s in layout.c_sic.slots() {
            entries.extend(MaterialSab::for_materials_containing(materials, s, ti, &[]));
        }
    }
    if let Some(t) = &laws.si_in_sic {
        let ti = tables.len();
        tables.push(t.clone());
        for s in [layout.si28, layout.si29, layout.si30] {
            entries.extend(MaterialSab::for_materials_containing(materials, s, ti, &[]));
        }
    }
    assign_material_sab(materials, nuclides, &tables, &entries)
}
