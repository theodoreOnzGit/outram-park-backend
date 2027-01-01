//! GitHub #462: migrating a driver from the nuclide-level binding
//! (`Nuclide::with_thermal_scattering`) to the per-material association
//! (`assign_material_sab`) must not move a result when the bound nuclide
//! appears only in the materials that name the table.
//!
//! Methodology: a three-region sphere in CORE data: a U-235 / H-1 / O-16
//! core (material 0), an O-16 shell with no hydrogen (material 1) and a
//! water reflector H-1 / O-16 (material 2). The old way binds H-1 (entry 1)
//! to H in H2O (embedded LEAPR deck, 293.6 K) and both H-bearing materials
//! reference it. The new way loads H-1 free and names the table for the same
//! two materials with `MaterialSab::for_materials_containing`. The same seed
//! and settings are run through `outrammc::Model::run`; the criterion is
//! bit-identical `k` per generation, and the check also asserts that the
//! shell never touches a bound entry.
//!
//! Result (2026-11-14): recorded on #462.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;

use njoy_outram_park_fork::leapr::decks::SabMaterial;
use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::outrammc as openmc;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;
use outram_mc_libs::material::speed::SpeedTier;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::material_sab::{assign_material_sab, MaterialSab};
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::material::thermal::ThermalScattering;
use outram_mc_libs::physics::keff::KeffSettings;
use outram_mc_libs::physics::compute::ThreadCount;
use outram_mc_libs::physics::transport_csg::{SourceBox};

const T: f64 = 293.6;
const NAMES: [&str; 3] = ["U235", "H1", "O16"];
/// H-1's place in [`NAMES`].
const H1: usize = 1;

/// The three spheres filled with `materials`.
fn geometry(materials: &[Material]) -> openmc::Geometry {
    let inner = openmc::Sphere(openmc::cm_exact(14.0));
    let shell = openmc::Sphere(openmc::cm_exact(15.0));
    let outer = openmc::Sphere(openmc::cm_exact(40.0)).vacuum();
    let t = ThermodynamicTemperature::new::<kelvin>(T);
    let cell = |i: usize, region| openmc::Cell::new(&materials[i], region).id(i as i32 + 1).temperature(t);
    openmc::Geometry::new(vec![
        cell(0, -&inner),
        cell(1, !&inner & -&shell),
        cell(2, !&shell & -&outer),
    ])
    .materials(&[&materials[0], &materials[1], &materials[2]])
}

fn model() -> (Vec<Material>, Vec<Nuclide>, ThermalScattering, SourceBox) {
    model_with(false)
}

/// `endf`: H-1 and O-16 reconstructed from the ENDF/B-VIII.0 tapes (the
/// pointwise tier the benchmark examples use), tsl-HinH2O from its tape.
fn model_with(endf: bool) -> (Vec<Material>, Vec<Nuclide>, ThermalScattering, SourceBox) {
    let (nuclides, table) = if endf {
        let load = |name: &str, file: &str| {
            let p = reference_endf(file).expect("tape");
            Nuclide::from_endf_file_with_speed(&p, name, T, SpeedTier::default()).unwrap()
        };
        let tsl = reference_endf("tsl-HinH2O.endf").expect("tsl tape");
        (
            vec![
                Nuclide::from_core("U235").unwrap(),
                load("H1", "n-001_H_001-ENDF8.0-Beta6.endf"),
                load("O16", "n-008_O_016-ENDF8.0.endf"),
            ],
            ThermalScattering::from_endf_file(tsl.to_str().unwrap(), 1, T, "c_H_in_H2O").unwrap(),
        )
    } else {
        (
            vec![
                Nuclide::from_core("U235").unwrap(),
                Nuclide::from_core("H1").unwrap(),
                Nuclide::from_core("O16").unwrap(),
            ],
            ThermalScattering::from_embedded_leapr_deck(SabMaterial::HInH2O, T, "HInH2O").unwrap(),
        )
    };
    let mat = |id, name: &str, composition: &[(&str, f64)]| named_material_in(&NAMES, id, name, composition, T);
    let materials = vec![
        mat(1, "solution", &[("U235", 1.7e-3), ("H1", 5.9e-2), ("O16", 3.3e-2)]),
        mat(2, "shell (no H)", &[("O16", 4.0e-2)]),
        mat(3, "reflector", &[("H1", 6.7e-2), ("O16", 3.3e-2)]),
    ];
    let h = 14.0 / 3f64.sqrt();
    let src = SourceBox { lower: Position::new(-h, -h, -h), upper: Position::new(h, h, h) };
    (materials, nuclides, table, src)
}

#[test]
fn per_material_association_is_bit_identical_to_the_nuclide_binding_when_only_bound_materials_share_it() {
    bit_identical(false);
}

#[test]
fn the_same_on_pointwise_endf_data() {
    if reference_endf("tsl-HinH2O.endf").is_none() {
        println!("SKIP: reference-data/endf not available");
        return;
    }
    bit_identical(true);
}

fn bit_identical(endf: bool) {
    let (materials, nuclides, table, src) = model_with(endf);
    let settings = KeffSettings { temperature_k: T, ..KeffSettings::new(300, 3, 6).seed(7) };
    let outram = |g: openmc::Geometry| openmc::Model::new(g, openmc::Settings::from_keff(&settings, src));
    // Old: H-1 bound at its own entry. New: a second H-1 entry carries the table.
    let geom = geometry(&materials).nuclide_order(&NAMES);

    // Old: H-1 bound at its own entry; solution and reflector reference it.
    let mut old_nucs = nuclides.clone();
    #[allow(deprecated)]
    {
        old_nucs[H1] = old_nucs[H1].clone().with_thermal_scattering(table.clone());
    }
    let old = match outram(geom.clone()).sequential().run(&old_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };

    // New: the same two materials name the table.
    let entries = MaterialSab::for_materials_containing(&materials, H1, 0, &[]);
    assert_eq!(entries.iter().map(|e| e.material).collect::<Vec<_>>(), vec![0, 2]);
    let (new_mats, new_nucs) =
        assign_material_sab(&materials, &nuclides, std::slice::from_ref(&table), &entries).unwrap();
    assert!(new_nucs[..3].iter().all(|n| !n.has_thermal_scattering()), "originals stay free");
    assert!(new_nucs[3].has_thermal_scattering());
    let tabled: Vec<Material> = materials
        .iter()
        .enumerate()
        .map(|(i, m)| if i == 1 { m.clone() } else { m.clone().add_s_alpha_beta(&table.name) })
        .collect();
    let new_geom = geometry(&tabled).nuclide_slots(&[("U235", None), ("H1", None), ("O16", None), ("H1", Some(table.name.as_str()))]);
    assert!(
        new_mats[1].components.iter().all(|c| !new_nucs[c.nuclide_idx].has_thermal_scattering()),
        "the hydrogen-free shell references no bound entry"
    );
    let new = match outram(new_geom.clone()).sequential().run(&new_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };

    println!(
        "old (nuclide-level) k = {:.5} +/- {:.5}; new (per-material) k = {:.5} +/- {:.5}",
        old.k_mean, old.k_std, new.k_mean, new.k_std
    );
    assert_eq!(old.k_by_generation, new.k_by_generation);
    assert_eq!(old.k_mean.to_bits(), new.k_mean.to_bits());

    // The other drivers too (hst009_keff runs `outrammc::Model::run`).
    let tc = ThreadCount::Fixed(2);
    let op = match outram(geom.clone()).threads(tc).run(&old_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let np = match outram(new_geom.clone()).threads(tc).run(&new_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(op.k_by_generation, np.k_by_generation, "par");
    let oh = match outram(geom.clone()).run(&old_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let nh = match outram(new_geom.clone()).run(&new_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(oh.k_by_generation, nh.k_by_generation, "hybrid");
    let oc = match outram(geom.clone()).run(&old_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let nc = match outram(new_geom.clone()).run(&new_nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    assert_eq!(oc.k_by_generation, nc.k_by_generation, "outrammc::Model::run");
}

#[test]
fn for_materials_containing_honours_the_exceptions() {
    let (materials, _, _, _) = model();
    let all = MaterialSab::for_materials_containing(&materials, H1, 0, &[]);
    let but_reflector = MaterialSab::for_materials_containing(&materials, H1, 0, &[2]);
    assert_eq!(all.len(), 2);
    assert_eq!(but_reflector.len(), 1);
    assert_eq!(but_reflector[0].material, 0);
    assert!(MaterialSab::for_materials_containing(&materials, 0, 0, &[0]).is_empty());
}
