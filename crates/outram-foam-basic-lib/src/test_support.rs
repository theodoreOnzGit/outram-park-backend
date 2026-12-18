// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Ong Kay Chen Theodore, National University of Singapore
//
// This file is part of Outram Park (outram-park-backend).

//! Small meshes for tests, shared by the outram-foam crates (gh:#2085,
//! maintainer 2026-12-16: the fixtures "should depend on
//! outram-foam-basic-lib").
//!
//! Until 2026-12-18 the same hand-built line mesh was written out in 23 test
//! modules across `outram-foam-basic-lib`, `outram-foam-appbuilder-lib`,
//! `outram-foam-turbulence-lib` and `outram-foam-multiphase`, differing only
//! in patch names, patch kinds and cell volume. [`line_mesh`] builds every one
//! of them: all of its coordinates are small integers, exact in `f64`, so the
//! mesh it returns is bit-identical to each hand-written copy.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use crate::mesh::fv_mesh::{BoundaryPatch, FvMesh, FvMeshBuilder, PatchKind};
use crate::primitives::Vector3;
use alloc::sync::Arc;

/// One boundary patch of a [`line_mesh`]: its name and kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineEnd {
    /// The patch name.
    pub name: &'static str,
    /// The patch kind.
    pub kind: PatchKind,
}

impl LineEnd {
    /// A generic [`PatchKind::Patch`] named `name`.
    pub const fn patch(name: &'static str) -> Self {
        Self { name, kind: PatchKind::Patch }
    }

    /// A [`PatchKind::Wall`] named `name`.
    pub const fn wall(name: &'static str) -> Self {
        Self { name, kind: PatchKind::Wall }
    }
}

/// `n` cells in a row along `x`, unit spacing, each of volume `cell_volume`.
///
/// - Cell `i` is centred at `x = i + 0.5`.
/// - Faces `0 .. n-1` are internal: face `i` at `x = i + 1`, owner `i`,
///   neighbour `i + 1`, area vector `+x̂`.
/// - Face `n - 1` is the `left` patch at `x = 0` (owner cell 0, area `−x̂`);
///   face `n` is the `right` patch at `x = n` (owner cell `n − 1`, area `+x̂`).
///
/// # Panics
///
/// If `n < 2`. A line needs at least one internal face, and every caller
/// passes a literal, so this is a mistake in the test that calls it.
pub fn line_mesh(n: usize, left: LineEnd, right: LineEnd, cell_volume: f64) -> Arc<FvMesh> {
    assert!(n >= 2, "a line mesh needs at least two cells, got {n}");
    let vx = |x: f64| Vector3::new(x, 0.0, 0.0);
    let n_internal = n - 1;

    let mut owner: Vec<usize> = (0..n_internal).collect();
    owner.push(0);
    owner.push(n - 1);
    let neighbour: Vec<usize> = (1..n).collect();

    let mut face_area_vectors: Vec<Vector3> = (0..n_internal).map(|_| vx(1.0)).collect();
    face_area_vectors.push(vx(-1.0));
    face_area_vectors.push(vx(1.0));

    let mut face_centres: Vec<Vector3> = (0..n_internal).map(|i| vx(i as f64 + 1.0)).collect();
    face_centres.push(vx(0.0));
    face_centres.push(vx(n as f64));

    let built = FvMeshBuilder::new()
        .n_cells(n)
        .n_internal_faces(n_internal)
        .owner(owner)
        .neighbour(neighbour)
        .patches(vec![
            BoundaryPatch::new(left.name, n_internal, 1, left.kind),
            BoundaryPatch::new(right.name, n_internal + 1, 1, right.kind),
        ])
        .cell_volumes(vec![cell_volume; n])
        .cell_centres((0..n).map(|i| vx(i as f64 + 0.5)).collect())
        .face_area_vectors(face_area_vectors)
        .face_centres(face_centres)
        .build();
    match built {
        Ok(mesh) => Arc::new(mesh),
        // Every array above is sized from `n` consistently, so the builder
        // has nothing to reject; an error here is a defect in this function.
        Err(e) => panic!("line_mesh({n}) built an inconsistent mesh: {e:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 3-cell mesh the copies wrote out by hand, field for field.
    #[test]
    fn three_cells_are_the_hand_written_copy() {
        let m = line_mesh(3, LineEnd::wall("wall"), LineEnd::patch("top"), 8.0);
        let vx = |x: f64| Vector3::new(x, 0.0, 0.0);
        assert_eq!(m.n_cells, 3);
        assert_eq!(m.n_internal_faces, 2);
        assert_eq!(m.owner, vec![0, 1, 0, 2]);
        assert_eq!(m.neighbour, vec![1, 2]);
        assert_eq!(m.cell_volumes, vec![8.0, 8.0, 8.0]);
        assert_eq!(m.cell_centres, vec![vx(0.5), vx(1.5), vx(2.5)]);
        assert_eq!(m.face_area_vectors, vec![vx(1.0), vx(1.0), vx(-1.0), vx(1.0)]);
        assert_eq!(m.face_centres, vec![vx(1.0), vx(2.0), vx(0.0), vx(3.0)]);
        assert_eq!(m.patches.len(), 2);
        assert_eq!((m.patches[0].name.as_str(), m.patches[0].start, m.patches[0].kind), ("wall", 2, PatchKind::Wall));
        assert_eq!((m.patches[1].name.as_str(), m.patches[1].start, m.patches[1].kind), ("top", 3, PatchKind::Patch));
    }

    /// The 4-cell inlet/outlet mesh of the multiphase tests.
    #[test]
    fn four_cells_are_the_multiphase_copy() {
        let m = line_mesh(4, LineEnd::patch("inlet"), LineEnd::patch("outlet"), 1.0);
        let vx = |x: f64| Vector3::new(x, 0.0, 0.0);
        assert_eq!(m.owner, vec![0, 1, 2, 0, 3]);
        assert_eq!(m.neighbour, vec![1, 2, 3]);
        assert_eq!(m.face_area_vectors, vec![vx(1.0), vx(1.0), vx(1.0), vx(-1.0), vx(1.0)]);
        assert_eq!(m.face_centres, vec![vx(1.0), vx(2.0), vx(3.0), vx(0.0), vx(4.0)]);
        assert_eq!((m.patches[0].start, m.patches[1].start), (3, 4));
    }
}
