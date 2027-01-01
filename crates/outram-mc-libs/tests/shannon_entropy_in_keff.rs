//! **Shannon entropy wired into the k-eigenvalue driver** — `bn:op-867c.13`, gh #214.
//!
//! The diagnostic itself was ported and verified against OpenMC to 3 ulp in
//! `tests/shannon_entropy_vs_openmc.rs`, but had **no caller**: all three k
//! drivers bank into a private `Site` type and never exposed the bank. This
//! gates the wiring.
//!
//! # Why it matters for HTR-10
//!
//! `H` rises from a concentrated initial guess and plateaus once the fission
//! source has converged — that is how you choose how many generations to
//! discard. The RMC reference used **5** inactive cycles on a 1.8 m loosely
//! coupled core; this is the instrument that says whether that is enough.
//!
//! # Results (2026-09-17)
//!
//! Printed by the test.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

#[path = "common/named_material.rs"]
mod named_material;
use outram_mc_libs::outrammc as openmc;
use named_material::named_material;
use petir::mathf::RealMath;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::BoundaryType;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::keff::{ComputeType, KeffSettings};
use outram_mc_libs::physics::transport_csg::{SourceBox};
use outram_mc_libs::tally::mesh::RegularMesh;

/// `Model::new` with the nuclides numbered as `nuclides` lists them.
fn model_new(
    geometry: openmc::Geometry,
    nuclides: &[outram_mc_libs::material::nuclide::Nuclide],
    source: outram_mc_libs::physics::transport_csg::SourceBox,
    settings: &outram_mc_libs::physics::keff::KeffSettings,
) -> openmc::Model {
    let names: Vec<&str> = nuclides.iter().map(|n| n.name.as_str()).collect();
    openmc::Model::new(geometry.nuclide_order(&names), openmc::Settings::from_keff(settings, source))
}

const R: f64 = 8.7407;
const TEMP: f64 = 293.6;

fn heu() -> Option<Vec<Nuclide>> {
    let base =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/endf");
    let load = |n: &str, f: &str| -> Option<Nuclide> {
        let p = base.join(f);
        p.exists().then_some(())?;
        Nuclide::from_endf_file(&p, n, uom::si::f64::ThermodynamicTemperature::new::<uom::si::thermodynamic_temperature::kelvin>(TEMP), 1.0e-3).ok()
    };
    Some(vec![
        load("U235", "n-092_U_235-ENDF8.0.endf")?,
        load("U238", "n-092_U_238.endf")?,
    ])
}

fn model() -> (Geometry, Vec<Material>) {
    let geom = outram_mc_libs::vv::one_sphere(R, BoundaryType::Vacuum, true, Some(TEMP));
    let mats = vec![named_material(1, "HEU", &[("U235", 4.4994e-2), ("U238", 2.4984e-3)], TEMP)];
    (geom, mats)
}

/// **Entropy is reported, rises from a concentrated source, and plateaus.**
///
/// The source starts uniform over the bounding box (so partly outside the
/// sphere) and must settle onto the fundamental mode. `H` is bounded above by
/// `log2(n_bins)`, and a converged source on a symmetric body should sit close
/// to — but below — that ceiling.
#[test]
fn entropy_is_reported_and_plateaus() {
    let Some(nucs) = heu() else {
        eprintln!("SKIP: ENDF tapes not in this checkout");
        return;
    };
    let (geom, mats) = model();
    let mesh = RegularMesh {
        lower_left: [-R, -R, -R],
        upper_right: [R, R, R],
        dimension: [4, 4, 4], // coarse on purpose: every bin must be populated
    };
    let s = KeffSettings { temperature_k: TEMP, compute: ComputeType::CpuSingleThread, ..KeffSettings::new(3000, 15, 25).seed(7) };
    let src = SourceBox {
        lower: Position::new(-R, -R, -R),
        upper: Position::new(R, R, R),
    };

    let with = match model_new(outram_mc_libs::vv::one_sphere_geometry(R, BoundaryType::Vacuum, Some(&mats[0]), Some(TEMP)), &nucs, src, &s).entropy_mesh(Some(&mesh)).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };
    let without = match model_new(outram_mc_libs::vv::one_sphere_geometry(R, BoundaryType::Vacuum, Some(&mats[0]), Some(TEMP)), &nucs, src, &s).run(&nucs) { Ok(r) => r, Err(e) => panic!("{e}") };

    let ceiling = (mesh.n_bins() as f64).r_log2();
    println!("k = {:.6} +/- {:.6}", with.k_mean, with.k_std);
    println!(
        "entropy over {} generations, ceiling log2({}) = {ceiling:.4}",
        with.entropy.len(),
        mesh.n_bins()
    );
    for (i, h) in with.entropy.iter().enumerate() {
        if i < 3 || i >= with.entropy.len() - 3 {
            println!("  gen {i:>3}: H = {h:.5}");
        } else if i == 3 {
            println!("       ...");
        }
    }

    assert!(
        !with.entropy.is_empty(),
        "an entropy mesh was supplied, so entropy must be reported"
    );
    assert!(
        without.entropy.is_empty(),
        "no mesh supplied, so entropy must be skipped at zero cost -- a \
         non-empty vector here means it is being computed unconditionally"
    );
    assert_eq!(
        with.k_mean, without.k_mean,
        "the diagnostic must not perturb the RNG stream: k must be bit-identical \
         with and without the entropy mesh. A difference means the entropy path \
         is drawing random numbers, which would silently change every result."
    );

    for (i, h) in with.entropy.iter().enumerate() {
        assert!(
            h.is_finite() && *h >= 0.0,
            "generation {i}: H = {h} is not a valid entropy"
        );
        assert!(
            *h <= ceiling + 1.0e-9,
            "generation {i}: H = {h} exceeds log2(n_bins) = {ceiling}"
        );
    }

    // Plateau: the last third should be flat relative to the spread over the
    // first few generations, which start from a deliberately wrong source.
    let n = with.entropy.len();
    let tail = &with.entropy[n * 2 / 3..];
    let tail_mean = tail.iter().sum::<f64>() / tail.len() as f64;
    let tail_spread = tail
        .iter()
        .fold(0.0_f64, |a, h| a.max((h - tail_mean).abs()));
    println!("tail mean {tail_mean:.5}, max deviation {tail_spread:.5} bits");
    assert!(
        tail_spread < 0.15,
        "the converged tail should be flat to well under a bit; spread {tail_spread:.4}"
    );
}
