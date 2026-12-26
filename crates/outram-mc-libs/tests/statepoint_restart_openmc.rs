// SPDX-License-Identifier: AGPL-3.0-only

//! Restart through `statepoint.h5`, both ways, against OpenMC bit for bit
//! (gh:#2234, phase 5). Research, education and V&V only.
//!
//! **Methodology.** `verification_and_validation/statepoint_restart/
//! openmc_inputs/make_reference.py` runs a bare HEU sphere with OpenMC v0.16.0
//! (`617d35a`), PETIR's maths shim and one thread, for one and two generations
//! per batch, keeping its state points at batches 2 (inactive) and 7. This
//! test (a) restarts from OpenMC's two files and requires OpenMC's k by
//! generation, combined k and tally sums; (b) runs the same model, writes its
//! own state point at batch 7, reads it back and requires the same; (c) with
//! `OUTRAM_WRITE_STATEPOINT=1` writes `ours_*.h5`, from which the script has
//! OpenMC restart; that run must equal OpenMC's restart from its own file.
//!
//! **Results** (2026-12-26): identical; see
//! `verification_and_validation/statepoint_restart/README.md`.
//!
//! `cargo test --release -p outram-mc-libs --test statepoint_restart_openmc -- --ignored`
//! with `OUTRAM_ICSBEP_XS` set to the library.

#![cfg(feature = "std")]

use outram_mc_libs::outrammc::data::DataLibrary;
use outram_mc_libs::outrammc::stats::{PointSource, SpatialKind};
use outram_mc_libs::outrammc::{
    self as openmc, cm, EnergyFilter, FilterKind, IndependentSource, Position, ScoreType as S, Tally,
};
use outram_mc_libs::physics::state_point::{StatePoint, StatePointSlot};
use outram_mc_libs::tally::filter::CellFilter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn model(per_batch: usize) -> openmc::Model {
    let fuel = openmc::Material::new("").add_nuclide("U235", 4.4994e-2).add_nuclide("U238", 2.4984e-3);
    let ball = openmc::Sphere(cm(8.7)).vacuum();
    let geometry = openmc::Geometry::new(vec![openmc::Cell::new(&fuel, -&ball)]);
    let mut settings = openmc::Settings::eigenvalue(500, 10, 4);
    settings.generations_per_batch = per_batch;
    settings.source = IndependentSource::new().space(SpatialKind::Point(PointSource { r: Position::ZERO })).into();
    openmc::Model::new(geometry, settings)
}

fn tally() -> Tally {
    let cell = FilterKind::Cell(CellFilter { cell_indices: vec![0] });
    let energy = FilterKind::Energy(EnergyFilter { bins: vec![0.0, 1.0e5, 2.0e6, 20.0e6] });
    Tally::new(1, "", vec![cell, energy], vec![S::Flux, S::Fission, S::Absorption])
}

fn fnv(values: impl Iterator<Item = f64>) -> u64 {
    values
        .flat_map(f64::to_le_bytes)
        .fold(0xcbf2_9ce4_8422_2325, |h, byte| (h ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

/// Run `built` with `scores`, and print the result as the script does.
fn run(mut built: openmc::Model, nuclides: &[outram_mc_libs::material::nuclide::Nuclide], scores: &mut Tally) -> String {
    let result = match built.run_tallied(nuclides, Some(scores)) {
        Ok(result) => result,
        Err(e) => panic!("{e}"),
    };
    let k: Vec<String> = result.k_by_generation.iter().map(|k| format!("{:016x}", k.to_bits())).collect();
    let Some((keff, sd)) = result.k_combined else {
        panic!("no combined k");
    };
    let combined = fnv([keff, sd].into_iter());
    let sums = fnv(scores.bins.iter().flat_map(|b| [b.sum, b.sum_sq]));
    format!("k {}\ncombined {combined:016x}\ntally {sums:016x}\n", k.join(" "))
}

fn restart(per_batch: usize, state: StatePoint, nuclides: &[outram_mc_libs::material::nuclide::Nuclide]) -> String {
    let mut built = model(per_batch);
    built.settings.options.restart = Some(Arc::new(state.clone()));
    let mut scores = tally();
    if let Some(saved) = state.tallies.first() {
        scores.bins = saved.bins.clone();
    }
    run(built, nuclides, &mut scores)
}

fn read(path: &Path) -> StatePoint {
    match StatePoint::from_statepoint(path, &[tally()]) {
        Ok(state) => state,
        Err(e) => panic!("{}: {e}", path.display()),
    }
}

#[test]
#[ignore = "needs the HDF5 library in OUTRAM_ICSBEP_XS"]
fn statepoint_files_restart_both_ways() {
    let library = match std::env::var("OUTRAM_ICSBEP_XS") {
        Ok(dir) => PathBuf::from(dir),
        Err(e) => panic!("OUTRAM_ICSBEP_XS: {e}"),
    };
    let inputs = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/statepoint_restart/openmc_inputs");
    let record = match std::fs::read_to_string(inputs.join("openmc_record.txt")) {
        Ok(text) => text,
        Err(e) => String::from(if std::env::var("OUTRAM_WRITE_STATEPOINT").is_ok() {
            ""
        } else {
            panic!("committed record: {e}")
        }),
    };
    // The four lines of each run, by its header.
    let openmc_run = |header: &str| -> String {
        let lines: Vec<&str> = record.lines().skip_while(|l| *l != header).skip(1).take(3).collect();
        assert_eq!(lines.len(), 3, "no '{header}' in the record");
        lines.iter().map(|l| format!("{l}\n")).collect()
    };
    let mut built = model(1);
    let data = DataLibrary::from_xml(library.join("cross_sections.xml")).and_then(|data| built.load_data(&data));
    let nuclides = match data {
        Ok(nuclides) => nuclides,
        Err(e) => panic!("{e}"),
    };

    for per_batch in [1, 2] {
        let mut first = model(per_batch);
        let slot = StatePointSlot::new(7 * per_batch);
        first.settings.options.state_point = Some(slot.clone());
        let mut scores = tally();
        let ours = run(first, &nuclides, &mut scores);
        let Some(state) = slot.get() else {
            panic!("no state point");
        };
        let path = if std::env::var("OUTRAM_WRITE_STATEPOINT").is_ok() {
            inputs.join(format!("ours_gpb{per_batch}.07.h5"))
        } else {
            std::env::temp_dir().join(format!("outram_sp_{}_{per_batch}.h5", std::process::id()))
        };
        if let Err(e) = state.write_statepoint(&path) {
            panic!("{e}");
        }
        if std::env::var("OUTRAM_WRITE_STATEPOINT").is_ok() {
            continue;
        }
        let whole = openmc_run(&format!("gpb {per_batch} uninterrupted"));
        assert_eq!(ours, whole, "uninterrupted, gpb {per_batch}");

        // The file holds the state.
        let back = read(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(back.source_bank, state.source_bank);
        assert_eq!(back.source_weight, state.source_weight);
        assert_eq!(back.source_delayed_group, state.source_delayed_group);
        assert_eq!(back.k_by_generation, state.k_by_generation);
        assert_eq!(back.keff_sums, state.keff_sums, "k sums, gpb {per_batch}");
        assert_eq!(restart(per_batch, back, &nuclides), whole, "our file, gpb {per_batch}");

        // OpenMC's own files, at an inactive and an active batch; and OpenMC
        // restarted from ours.
        for name in [format!("openmc_gpb{per_batch}.02.h5"), format!("openmc_gpb{per_batch}.07.h5")] {
            let theirs = read(&inputs.join(&name));
            if name.ends_with("07.h5") {
                assert_eq!(theirs.source_bank, state.source_bank, "{name}: bank");
                assert_eq!(theirs.keff_sums, state.keff_sums, "{name}: k sums");
            }
            assert_eq!(restart(per_batch, theirs, &nuclides), whole, "{name}");
            let openmc = openmc_run(&format!("gpb {per_batch} restart {name}"));
            if name.ends_with("02.h5") {
                // OpenMC finding: restarted in an inactive batch, it never
                // switches its tallies on (`initialize_batch`), so it has no
                // results to compare. Its k must still be the same.
                assert_eq!(openmc.lines().take(2).collect::<Vec<_>>(), whole.lines().take(2).collect::<Vec<_>>());
                assert_eq!(openmc.lines().nth(2), Some("tally none"));
            } else if per_batch == 1 {
                assert_eq!(openmc, whole, "OpenMC from {name}");
            } else {
                // OpenMC finding: `restart_set_keff` indexes `k_generation` by
                // batch, so with several generations per batch its restarted
                // run is not its uninterrupted one. Ours is.
                assert_ne!(openmc, whole, "OpenMC from {name}");
            }
        }
        // OpenMC does with our file what it does with its own.
        assert_eq!(
            openmc_run(&format!("gpb {per_batch} restart ours_gpb{per_batch}.07.h5")),
            openmc_run(&format!("gpb {per_batch} restart openmc_gpb{per_batch}.07.h5")),
            "OpenMC from ours"
        );
    }
}
