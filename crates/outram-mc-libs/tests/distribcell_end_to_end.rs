// SPDX-License-Identifier: AGPL-3.0-only

//! **A distribcell tally, end to end** — GitHub #261.
//!
//! The offset tables and the filter each have their own unit tests. This is
//! the one that runs **transport** and checks the two are actually connected:
//! that `FilterEvent::cell_instance` is set from the tables, that the filter
//! reads it, and that the per-instance bins end up distinguishable.
//!
//! # Why an end-to-end test and not just the units
//!
//! Because the failure this is guarding against is precisely a *disconnected*
//! unit. #261's first increment shipped eight filters that passed their own
//! tests and could not be put on a tally. The distribcell tables could pass
//! theirs and never be consulted by the transport, and every per-instance
//! tally would then come back with one populated bin — which looks like a
//! geometry with one instance rather than like a broken wiring.
//!
//! # The case
//!
//! A 1 × 4 × 1 lattice of identical tiles, each holding the same target cell,
//! so there are **four instances of one cell**. A point source sits in tile 0.
//! Flux is tallied with a `DistribcellFilter`.
//!
//! The tiles are void, so neutrons stream; with the source at one end the flux
//! must fall monotonically along the lattice and **every** instance must be
//! reached. Both halves matter: all-four-reached rules out a filter that only
//! ever sees instance 0, and monotone-decreasing rules out one that scrambles
//! the instance numbering.
//!
//! # Results, 2026-09-22
//!
//! Printed at run time.

use outram_mc_libs::geometry::cell::{inside, outside};
use outram_mc_libs::geometry::cell::{Cell, CellFill, HalfSpaceSense, RegionToken};
use outram_mc_libs::geometry::distribcell::DistribcellOffsets;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::lattice::{Lattice, RectLattice};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::geometry::surface::{
    BoundaryType, SurfaceKind, };
use outram_mc_libs::geometry::universe::Universe;
use outram_mc_libs::physics::fixed_source::{
    FixedSource, };
use outram_mc_libs::tally::filter::{Filter, FilterEvent, FilterKind};
use outram_mc_libs::tally::filter_extra::DistribcellFilter;
use outram_mc_libs::tally::tally::{ScoreType, Tally};

const N_TILES: usize = 4;
const PITCH: f64 = 5.0;

/// Root universe: one cell filled by a 1 × 4 × 1 lattice; every tile is
/// universe 1, whose single cell (index 1) is the target.
fn lattice_geometry() -> Geometry {
    // The outer box, vacuum on every face.
    let half_y = 0.5 * PITCH * N_TILES as f64;
    let surfaces = vec![
        SurfaceKind::x_plane(-0.5 * PITCH, BoundaryType::Vacuum),
        SurfaceKind::x_plane(0.5 * PITCH, BoundaryType::Vacuum),
        SurfaceKind::y_plane(-half_y, BoundaryType::Vacuum),
        SurfaceKind::y_plane(half_y, BoundaryType::Vacuum),
        SurfaceKind::z_plane(-0.5 * PITCH, BoundaryType::Vacuum),
        SurfaceKind::z_plane(0.5 * PITCH, BoundaryType::Vacuum),
    ];
    let mut region = (outside(0) & inside(1)).tokens();
    for s in 2..6 {
        region.push(RegionToken::HalfSpace {
            surface_idx: s,
            sense: if s % 2 == 0 { HalfSpaceSense::Outside } else { HalfSpaceSense::Inside },
        });
        region.push(RegionToken::Intersection);
    }
    // The tile cell: everything (the lattice bounds it).
    let tile_region = inside(1).tokens();
    Geometry::new(surfaces, vec![
            Cell::fill(1, region, CellFill::Lattice(0), Position::ZERO),
            Cell::fill(2, tile_region, CellFill::Void, Position::ZERO),
        ], vec![
            Universe::new(0, vec![0]),
            Universe::new(1, vec![1]),
        ], vec![Lattice::Rect(RectLattice::new(1, [1, N_TILES, 1], Position::new(-0.5 * PITCH, -half_y, -0.5 * PITCH), [PITCH, PITCH, PITCH], vec![1; N_TILES]))], 0)
}

/// **THE GATE.** A distribcell tally distinguishes the four instances.
#[test]
fn a_distribcell_tally_distinguishes_lattice_instances() {
    let geom = lattice_geometry();
    let offsets = DistribcellOffsets::build(&geom, 1).expect("offset tables");
    assert_eq!(
        offsets.n_instances, N_TILES,
        "a 1x{N_TILES}x1 lattice of a one-instance universe has {N_TILES} instances"
    );

    let mut tally = Tally::new(1, "per-instance flux", vec![FilterKind::Distribcell(DistribcellFilter {
            cell_idx: 1,
            n_instances: offsets.n_instances,
        })], vec![ScoreType::Flux]);

    // Source at the centre of tile 0 (the most negative y).
    let half_y = 0.5 * PITCH * N_TILES as f64;
    let src = FixedSource::Point {
        r: Position::new(0.0, -half_y + 0.5 * PITCH, 0.0),
        energy_ev: 2.0e6,
    };
    outram_mc_libs::outrammc::Model::from_geometry(&geom, &[]).with_settings(outram_mc_libs::outrammc::Settings::fixed_source(2000, 10)).with_source(src.clone()).run_fixed_source_traced(&[], Some(&mut tally), None, None, Some(&offsets));

    let flux: Vec<f64> = tally.bins.iter().map(|b| b.sum).collect();
    println!("per-instance flux: {flux:?}");

    assert!(
        flux.iter().all(|&f| f > 0.0),
        "instance {:?} was never reached. A filter that only ever sees instance 0 \
         looks like a geometry with one instance rather than like broken wiring, \
         which is why this checks ALL of them: {flux:?}",
        flux.iter().position(|&f| f <= 0.0)
    );
    assert!(
        flux.windows(2).all(|w| w[0] > w[1]),
        "the flux must fall monotonically away from the source tile; {flux:?} does \
         not, which means the instance numbering is scrambled"
    );
    // Instance 0 holds the source, so it must dominate.
    let total: f64 = flux.iter().sum();
    assert!(
        flux[0] / total > 0.4,
        "the source tile holds only {:.1} % of the flux",
        100.0 * flux[0] / total
    );
}

/// ~~Without the offset tables the filter declines every event.~~ **CHANGED
/// 2026-12-25** (gh:#2201): the fixed-source driver builds the tables a
/// distribcell tally needs, as OpenMC does, so a run given none scores exactly
/// as a run given them. The guard that survives is the filter's own: an event
/// with no instance is declined, **never binned into 0.**
#[test]
fn without_supplied_tables_the_driver_builds_them_and_the_filter_still_declines_no_instance() {
    let geom = lattice_geometry();
    let filter = DistribcellFilter { cell_idx: 1, n_instances: N_TILES };
    let event = FilterEvent { cell_idx: 1, cell_instance: None, ..Default::default() };
    assert_eq!(filter.get_bin(&event), None);

    let half_y = 0.5 * PITCH * N_TILES as f64;
    let src = FixedSource::Point {
        r: Position::new(0.0, -half_y + 0.5 * PITCH, 0.0),
        energy_ev: 2.0e6,
    };
    let run = |offsets| {
        let mut tally = Tally::new(1, "per-instance flux", vec![FilterKind::Distribcell(filter.clone())], vec![ScoreType::Flux]);
        outram_mc_libs::outrammc::Model::from_geometry(&geom, &[])
            .with_settings(outram_mc_libs::outrammc::Settings::fixed_source(400, 5))
            .with_source(src.clone()).run_fixed_source_traced(&[], Some(&mut tally), None, None, offsets);
        tally.bins.iter().map(|b| b.sum.to_bits()).collect::<Vec<u64>>()
    };
    let offsets = DistribcellOffsets::build(&geom, 1).expect("offset tables");
    let built = run(None);
    assert_eq!(built, run(Some(&offsets)));
    assert!(built.iter().all(|&f| f != 0), "every instance is reached");
}
