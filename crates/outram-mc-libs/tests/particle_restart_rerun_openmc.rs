// SPDX-License-Identifier: AGPL-3.0-only

//! `Model::run_particle_restart` against `openmc -r`, state for state
//! (gh:#2234, phase 5). Research, education and V&V only.
//!
//! **Methodology.** `verification_and_validation/particle_restart_rerun/
//! openmc_inputs/make_reference.py` writes a particle restart file for each of
//! five source sites (eigenvalue and fixed source, fast to thermal) and runs
//! OpenMC v0.16.0 (`617d35a`) on it with `-t`, PETIR's maths shim and one
//! thread, on ENDF/B-VIII.0. This test runs the same sites here and requires
//! the same number of track states and the same FNV-1a digest of
//! (r, u, E, time) over them, bit for bit.
//!
//! **Results** (2026-12-26): all five identical; see
//! `verification_and_validation/particle_restart_rerun/README.md`.
//!
//! `cargo test --release -p outram-mc-libs --test particle_restart_rerun_openmc -- --ignored`
//! with `OUTRAM_ICSBEP_XS` set to the library.

#![cfg(feature = "std")]

use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::lib::TrackRecorder;
use outram_mc_libs::outrammc::{self as openmc, cm, IndependentSource, Position};
use outram_mc_libs::outrammc::stats::{PointSource, SpatialKind};
use outram_mc_libs::physics::lost::LostParticle;
use std::path::PathBuf;

fn model(run_mode: &str) -> openmc::Model {
    let fuel = openmc::Material::new("").add_nuclide("U235", 4.4994e-2).add_nuclide("U238", 2.4984e-3);
    let water = openmc::Material::new("")
        .add_nuclide("H1", 6.6e-2)
        .add_nuclide("O16", 3.3e-2)
        .add_s_alpha_beta("c_H_in_H2O");
    let ball = openmc::Sphere(cm(6.0));
    let out = openmc::Sphere(cm(11.0)).vacuum();
    let geometry = openmc::Geometry::new(vec![
        openmc::Cell::new(&fuel, -&ball),
        openmc::Cell::new(&water, !&ball & -&out),
    ]);
    let mut settings = match run_mode {
        "eigenvalue" => openmc::Settings::eigenvalue(500, 6, 2),
        "fixed_source" => openmc::Settings::fixed_source(500, 6),
        other => panic!("run mode {other}"),
    };
    settings.source = IndependentSource::new().space(SpatialKind::Point(PointSource { r: Position::ZERO })).into();
    openmc::Model::new(geometry, settings)
}

fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn particle_restart_tracks_match_openmc() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let record = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/particle_restart_rerun/openmc_inputs/openmc_record.txt");
    let record = match std::fs::read_to_string(&record) {
        Ok(text) => text,
        Err(e) => panic!("committed: {}: {e}", record.display()),
    };
    assert_eq!(record.lines().count(), 5, "particles in the record");
    for line in record.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(fields.len(), 12, "{line}");
        let number = |i: usize| match fields[i].parse::<f64>() {
            Ok(x) => x,
            Err(e) => panic!("{line}: {e}"),
        };
        let particle = LostParticle {
            batch: number(1) as usize,
            generation: 1,
            id: number(2) as u64,
            e: number(3),
            r: Position::new(number(4), number(5), number(6)),
            u: outram_mc_libs::geometry::position::Direction::new(number(7), number(8), number(9)),
            wgt: 1.0,
            time: 0.0,
        };
        let mut built = model(fields[0]);
        let data = DataLibrary::from_xml(library.join("cross_sections.xml")).and_then(|data| built.load_data(&data));
        let nuclides = match data {
            Ok(nuclides) => nuclides,
            Err(e) => panic!("{e}"),
        };
        let mut recorder = TrackRecorder::new(10_000, 100_000);
        built.run_particle_restart(&nuclides, &particle, &mut recorder);
        let states: Vec<_> = recorder.tracks.iter().flat_map(|t| t.states.iter()).collect();
        let digest = fnv(states.iter().flat_map(|s| {
            [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy, s.time].into_iter().flat_map(f64::to_le_bytes)
        }));
        assert_eq!((states.len().to_string().as_str(), format!("0x{digest:016x}").as_str()), (fields[10], fields[11]), "{line}");
    }
}
