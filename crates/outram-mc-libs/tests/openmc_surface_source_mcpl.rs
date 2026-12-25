// SPDX-License-Identifier: AGPL-3.0-only

//! OpenMC's `surface_source` regression test, MCPL cases (v0.16.0 `617d35a`),
//! with the Python-like `outrammc` API (gh:#2201). Research, education and
//! V&V only.
//!
//! **Methodology.** The test's two MCPL decks (void spheres, 1000 particles,
//! 10 batches, no nuclear data). Reference: PETIR-shimmed OpenMC on one
//! thread with `libmcpl` from the `mcpl` Python package, run by
//! `openmc_inputs/run_deck.py`. Write case: the port's recorded sites, written
//! as MCPL, against OpenMC's `surface_source.mcpl`, byte for byte (FNV-1a
//! over the whole file), with one substitution: the port
//! names itself `outram-mc-libs` in the header, and the test writes OpenMC's
//! name there instead. Read case: the port replays those bytes; flux tally
//! and particle tracks against OpenMC reading the same file.
//!
//! **Results (2026-12-25).** The 36 113-byte files are identical apart from
//! that name, and the read
//! case's flux tally and 4477 track states are bit-identical.
#![cfg(feature = "std")]
// The deck tracks as OpenMC does (gh:#1715).
#![allow(deprecated)]

use outram_mc_libs::outrammc::lib::{
    encode_mcpl, mcpl_source_sites, write_mcpl_source_point, FixedSource, ParticleSite, SurfaceCrossing, SurfaceSource, TrackRecorder,
};
use outram_mc_libs::outrammc::stats::{AngleKind, EnergyKind, IsotropicAngle, PointSource, SpatialKind, WattSpectrum};
use outram_mc_libs::outrammc::{self, cm, Cell, Direction, FilterKind, Geometry, IndependentSource, Position, ScoreType, Surface, Tally, Universe};

fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

fn fnv_f64(values: &[f64]) -> u64 {
    fnv(values.iter().flat_map(|x| x.to_le_bytes()))
}

/// The deck's four nested spheres, and the inner one.
fn model() -> (Geometry, Surface) {
    let sphere = |r: f64| outrammc::SphereAt([cm(0.0), cm(0.0), cm(0.0)], cm(r));
    let (s0, s1, s2) = (sphere(1.0), sphere(2.0), sphere(2.5));
    let s3 = sphere(4.0).boundary_type(outrammc::BoundaryType::Vacuum);
    let u = Universe::new(vec![
        Cell::new(outrammc::Fill::Void, -&s0).id(1),
        Cell::new(outrammc::Fill::Void, !&s0 & -&s1).id(2),
        Cell::new(outrammc::Fill::Void, !&s1 & -&s2).id(3),
        Cell::new(outrammc::Fill::Void, !&s2 & -&s3).id(4),
    ]);
    (Geometry::from_universe(u).materials(&[]), s0)
}

/// The write case's recorded sites as the bytes of an MCPL file.
fn written() -> Vec<u8> {
    let (geometry, s0) = model();
    let Some(FilterKind::Surface(filter)) = geometry.surface_filter(&[&s0]) else { panic!("surface not in the geometry") };
    let settings = outrammc::Settings::fixed_source(1000, 10).seed(1);
    let run = outrammc::Model::new(geometry, settings);
    let mut recorded = SurfaceSource::recording(filter.surface_indices, 1000);
    let source = FixedSource::Independent(std::sync::Arc::new(IndependentSource { spatial: SpatialKind::Point(PointSource { r: Position::new(0.0, 0.0, 0.0) }), energy: EnergyKind::Watt(WattSpectrum { a: 0.988e6, b: 2.249e-6 }), angle: AngleKind::Isotropic(IsotropicAngle), strength: 1.0, time: None }));
    let _ = run.run_fixed_source_traced(&[], &source, None, None, Some(&mut recorded), None);
    recorded.accept_truncated();
    let sites: Vec<ParticleSite> = recorded
        .crossings
        .iter()
        .map(|c| ParticleSite {
            r: Position::new(c.r.x, c.r.y, c.r.z),
            u: Direction::new(c.u.u, c.u.v, c.u.w),
            e: c.energy,
            time: c.time,
            wgt: c.weight,
            particle: 2112,
        })
        .collect();
    let mut file = match write_mcpl_source_point(&sites, Some(10_000)) {
        Ok(f) => f,
        Err(e) => panic!("MCPL: {e:?}"),
    };
    // The one field the port must not copy: the writing program's name.
    file.header.source_name = "OpenMC 0.16.0".into();
    match encode_mcpl(&file) {
        Ok(b) => b,
        Err(e) => panic!("MCPL: {e:?}"),
    }
}

#[test]
fn surface_source_write_mcpl_matches_openmc() {
    let bytes = written();
    assert_eq!(bytes.len(), 36_113);
    assert_eq!(fnv(bytes.iter().copied()), 0xe652_31d9_e505_a783, "surface_source.mcpl");
}

fn assert_tally(tally: &Tally, bins: usize, expected: u64) {
    assert_eq!(tally.bins.len(), bins, "tally {} bin count", tally.id);
    let values: Vec<f64> = tally.bins.iter().flat_map(|b| [b.sum, b.sum_sq]).collect();
    assert_eq!(fnv_f64(&values), expected, "tally {} sum and sum_sq", tally.id);
}

#[test]
fn surface_source_read_mcpl_matches_openmc() {
    let sites = match mcpl_source_sites(&written()) {
        Ok(s) => s,
        Err(e) => panic!("MCPL: {e:?}"),
    };
    let mut replay = SurfaceSource::recording(Vec::new(), sites.len());
    for s in &sites {
        replay.record(SurfaceCrossing { r: s.r, u: s.u, energy: s.e, weight: s.wgt, surface_idx: 0, time: s.time });
    }
    let source = FixedSource::Surface(std::sync::Arc::new(replay));
    let (geometry, _) = model();
    let cell = match geometry.cell_filter(&[3]) {
        Ok(f) => f,
        Err(id) => panic!("no cell {id}"),
    };
    let run = outrammc::Model::new(geometry, outrammc::Settings::fixed_source(1000, 10).seed(1));
    let mut tally = Tally::new(1, "", vec![cell], vec![ScoreType::Flux]);
    let _ = run.run_fixed_source(&[], &source, Some(&mut tally));
    assert_tally(&tally, 1, 0x75dc_bad8_4586_34d5);
    let mut recorder = TrackRecorder::new(100_000, 100_000);
    let _ = run.run_fixed_source_traced(&[], &source, None, Some(&mut recorder), None, None);
    recorder.finish();
    let values: Vec<f64> = recorder
        .tracks
        .iter()
        .flat_map(|t| t.states.iter())
        .take(4477)
        .flat_map(|s| [s.r.x, s.r.y, s.r.z, s.u.u, s.u.v, s.u.w, s.energy, s.time])
        .collect();
    assert_eq!(values.len(), 4477 * 8, "track states");
    assert_eq!(fnv_f64(&values), 0xb765_ee80_92a7_aba7, "particle tracks");
}
