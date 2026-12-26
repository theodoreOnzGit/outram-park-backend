// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors

//! What the HTR-10 builders share: the material slots as `openmc.Material`
//! placeholders, and the surface list that returns an existing z-plane or
//! z-cylinder instead of making a second one in the same place.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use outram_mc_libs::geometry::lattice::{HexLattice, HexOrientation};
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc::{self as openmc, cm_exact};

use super::core_model::mat;

/// One placeholder `openmc.Material` per slot of the run's material set
/// (`core_model::mat`). The geometry is lowered with [`Self::all`] listed
/// first, so a cell's material index is its slot.
#[derive(Debug, Clone)]
pub(crate) struct Slots(Vec<openmc::Material>);

impl Slots {
    pub(crate) fn new() -> Self {
        Self((0..mat::ZONED_COUNT).map(|i| openmc::Material::new(&alloc::format!("slot {i}"))).collect())
    }

    /// The material of slot `i`.
    pub(crate) fn m(&self, i: usize) -> &openmc::Material {
        &self.0[i]
    }

    /// Every slot, in order.
    pub(crate) fn all(&self) -> Vec<&openmc::Material> {
        self.0.iter().collect()
    }
}

/// The z-planes and z-cylinders already made.
///
/// Two surfaces at the same place with different identities are a tracking
/// hazard: a particle recorded as ON one is re-judged against the other by a
/// sign that round-off owns. So every z-plane and z-cylinder is looked up
/// before it is created, and an existing one (including an outer-boundary
/// one, whose boundary condition then applies) is reused.
#[derive(Debug, Default)]
pub(crate) struct Surfaces {
    planes: Vec<(f64, openmc::Surface)>,
    cylinders: Vec<([f64; 3], openmc::Surface)>,
}

impl Surfaces {
    /// Record a z-plane made at `z0` \[cm\], and hand it back.
    pub(crate) fn keep_plane(&mut self, z0: f64, s: openmc::Surface) -> openmc::Surface {
        self.planes.push((z0, s.clone()));
        s
    }

    /// Record a z-cylinder made at `(x0, y0, r)` \[cm\], and hand it back.
    pub(crate) fn keep_cylinder(&mut self, x0: f64, y0: f64, r: f64, s: openmc::Surface) -> openmc::Surface {
        self.cylinders.push(([x0, y0, r], s.clone()));
        s
    }

    /// The plane `z = z0`, made if there is none.
    pub(crate) fn zplane(&mut self, z0: f64) -> openmc::Surface {
        if let Some((_, s)) = self.planes.iter().find(|(z, _)| (z - z0).abs() < 1.0e-7) {
            return s.clone();
        }
        self.keep_plane(z0, openmc::ZPlane(cm_exact(z0)))
    }

    /// The cylinder of radius `r` about `(x0, y0)`, made if there is none.
    pub(crate) fn zcyl(&mut self, x0: f64, y0: f64, r: f64) -> openmc::Surface {
        let same = |p: &[f64; 3]| (p[0] - x0).abs() < 1.0e-9 && (p[1] - y0).abs() < 1.0e-9 && (p[2] - r).abs() < 1.0e-9;
        if let Some((_, s)) = self.cylinders.iter().find(|(p, _)| same(p)) {
            return s.clone();
        }
        self.keep_cylinder(x0, y0, r, openmc::ZCylinderAt(cm_exact(x0), cm_exact(y0), cm_exact(r)))
    }
}

/// The levels of a Y-oriented `openmc.HexLattice` with `n_rings` rings, each
/// tile's universe given by its axial index `(a, b, level)`; `outer` where
/// `tile` gives none.
///
/// The ring position of `(a, b)` is read off the index lattice itself (built
/// with a distinct number in every tile), so no ring ordering convention is
/// written a second time here.
pub(crate) fn hex_levels(
    n_rings: usize,
    n_levels: usize,
    pitch: f64,
    height: f64,
    tiles: impl IntoIterator<Item = (i32, i32, i32, openmc::Universe)>,
    outer: &openmc::Universe,
) -> Vec<Vec<Vec<openmc::Universe>>> {
    let ring_sizes = || (0..n_rings).rev().map(|r| if r == 0 { 1 } else { 6 * r });
    let mut next = 0;
    let numbered: Vec<Vec<Vec<usize>>> = (0..n_levels)
        .map(|_| {
            ring_sizes()
                .map(|n| {
                    let ring = (next..next + n).collect();
                    next += n;
                    ring
                })
                .collect()
        })
        .collect();
    let probe = HexLattice::from_rings_3d(0, HexOrientation::Y, Position::ZERO, pitch, height, &numbered, None);
    let mut flat = vec![outer.clone(); next];
    let nr = n_rings as i32;
    for (a, b, level, universe) in tiles {
        let i = [a + nr - 1, b + nr - 1, level];
        debug_assert!(probe.are_valid_indices(i));
        flat[probe.universes[probe.flat_index(i)] as usize] = universe;
    }
    let mut flat = flat.into_iter();
    (0..n_levels)
        .map(|_| ring_sizes().map(|n| flat.by_ref().take(n).collect()).collect())
        .collect()
}
