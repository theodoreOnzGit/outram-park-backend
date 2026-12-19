// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// Derived from OpenFOAM (www.openfoam.com)
// Copyright (C) 2004-2023 OpenFOAM Foundation
// Copyright (C) 2016-2023 OpenCFD Ltd.
//
// This file is part of OUTRAM PARK.
//
// OUTRAM PARK is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or (at your
// option) any later version.
//
// OUTRAM PARK is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with OUTRAM PARK.  If not, see <https://www.gnu.org/licenses/>.
//
// MOVED 2026-12-18 (gh:#2085) from `tutorials/pimple_foam_cavity.rs`, whose
// helpers were also copied whole into `outram-foam-cli/tests/ci_smoke/cavity.rs`.
// The arithmetic is unchanged. What changed: the case folder is an argument
// (the two tests read the same case data from different manifest dirs),
// `expect`/`unwrap_or_else` became explicit `match`es returning `Err`, the
// three solver builders share `build_solver`, and `run_grid` returns its CSV
// for the caller to write instead of writing it.

//! The lid-driven cavity (pimpleFoam, `tutorials/cases/pimple_foam_cavity`):
//! the solver set-up, the centreline profile and the Ghia et al. (1982)
//! Re = 100 reference, shared by the tutorial V&V test
//! `tutorials/pimple_foam_cavity.rs` and its CI smoke copy in `outram-foam-cli`.
//!
//! Reference: Ghia, Ghia & Shin (1982), *J. Comput. Phys.* 48, 387–411,
//! Table I (vertical centreline `U_x` at Re = 100).

use crate::io::control_dict::{ControlDict, StartControl, StopControl};
use crate::io::field_reader::{read_vol_scalar_field_full, read_vol_vector_field_full};
use crate::io::fv_schemes::FvSchemes;
use crate::io::fv_solution::FvSolution;
use crate::io::poly_mesh::read_poly_mesh;
use crate::solvers::pimple_foam::PimpleFoam;
use outram_foam_basic_lib::mesh::fv_mesh::FvMesh;
use outram_foam_basic_lib::prelude::{Vector3, VolScalarField};
use std::path::Path;
use std::sync::Arc;

/// Lid velocity \[m/s\]; must match the case's `0/U`.
pub const U_LID: f64 = 1.0;
/// Cavity side length \[m\]; must match `blockMeshDict` (`convertToMeters 0.1`).
pub const L: f64 = 0.1;
/// z-extent of the 2-D slice \[m\].
pub const DEPTH: f64 = 0.01;
/// Kinematic viscosity of the shipped case (`transportProperties`), giving
/// Re = `U_LID·L/NU` = 10.
pub const NU: f64 = 0.01;

/// Ghia et al. (1982) Re = 100: the 17 `y/L` stations of the vertical centreline.
pub const GHIA_Y: [f64; 17] = [
    0.0000, 0.0547, 0.0625, 0.0703, 0.1016, 0.1719, 0.2813, 0.4531, 0.5000, 0.6172, 0.7344, 0.8516,
    0.9531, 0.9609, 0.9688, 0.9766, 1.0000,
];
/// Ghia et al. (1982) Re = 100: `U_x / U_lid` at [`GHIA_Y`].
pub const GHIA_UX: [f64; 17] = [
    0.00000, -0.03717, -0.04192, -0.04775, -0.06434, -0.10150, -0.15662, -0.21090, -0.20581,
    -0.13641, 0.00332, 0.23151, 0.68717, 0.73722, 0.78871, 0.84123, 1.00000,
];

/// A pure-PISO `PimpleFoam` (nOuterCorrectors = 1, nCorrectors = 2, i.e.
/// icoFoam) on `mesh`, with the case's `0/U` and `0/p` and a uniform `nu`.
///
/// `dt` = 5e-3 is the step icoFoam uses for the shipped case (Co ≈ 0.85),
/// possible because the solver includes the `fvc::ddtCorr` Rhie–Chow flux
/// correction; without it the stability limit is Co ≈ 0.1.
pub fn build_solver(
    case_dir: &Path,
    mesh: Arc<FvMesh>,
    nu: f64,
    end_time: f64,
    dt: f64,
) -> Result<PimpleFoam, String> {
    let control = ControlDict {
        start: StartControl::StartTime(0.0),
        stop: StopControl::EndTime(end_time),
        delta_t: dt,
        ..ControlDict::default()
    };
    let schemes = FvSchemes::default();
    let mut solution = FvSolution::default();
    solution.pimple.n_outer_correctors = 1; // pure PISO ≡ icoFoam
    solution.pimple.n_correctors = 2;

    let mut solver = PimpleFoam::new(mesh.clone(), control, schemes, solution).with_esi_pcg_solvers();
    solver.u = match read_vol_vector_field_full(&case_dir.join("0").join("U"), &mesh) {
        Ok(u) => u,
        Err(e) => return Err(format!("read 0/U failed: {e:?}")),
    };
    solver.p = match read_vol_scalar_field_full(&case_dir.join("0").join("p"), &mesh) {
        Ok(p) => p,
        Err(e) => return Err(format!("read 0/p failed: {e:?}")),
    };
    solver.nu = VolScalarField::uniform("nu", mesh, nu);
    Ok(solver)
}

/// [`build_solver`] on the shipped 20×20 mesh (`constant/polyMesh`).
pub fn build_solver_shipped(case_dir: &Path, nu: f64, end_time: f64, dt: f64) -> Result<PimpleFoam, String> {
    let mesh = match read_poly_mesh(&case_dir.join("constant").join("polyMesh")) {
        Ok(m) => m,
        Err(e) => return Err(format!("read_poly_mesh failed: {e:?}")),
    };
    build_solver(case_dir, mesh, nu, end_time, dt)
}

/// [`build_solver`] on the 41×41 refined mesh (`constant_fine_mesh/polyMesh`,
/// 1681 cells). `0/U` and `0/p` are uniform with patch-based boundary
/// conditions, so the same files apply: the reader sizes the boundary fields
/// from the loaded mesh's patches.
pub fn build_solver_fine(case_dir: &Path, nu: f64, end_time: f64, dt: f64) -> Result<PimpleFoam, String> {
    let mesh = match read_poly_mesh(&case_dir.join("constant_fine_mesh").join("polyMesh")) {
        Ok(m) => m,
        Err(e) => return Err(format!("read_poly_mesh (fine) failed: {e:?}")),
    };
    build_solver(case_dir, mesh, nu, end_time, dt)
}

/// The shipped `system/blockMeshDict` with only the cell count changed, so an
/// `n`×`n`×1 cavity is geometrically identical to the shipped case (0.1 m
/// square, 0.01 m deep, `movingWall` / `fixedWalls` / `frontAndBack`) in
/// every respect except resolution. Substituting into the real dict rather
/// than writing a fresh one keeps the refined meshes from drifting from the
/// shipped one in scale, vertex order, patch naming or patch type.
pub fn block_mesh_dict(case_dir: &Path, n: usize) -> Result<String, String> {
    let path = case_dir.join("system").join("blockMeshDict");
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => return Err(format!("read {} failed: {e}", path.display())),
    };
    match src.contains("(20 20 1)") {
        true => Ok(src.replace("(20 20 1)", &format!("({n} {n} 1)"))),
        false => Err("blockMeshDict no longer declares `(20 20 1)`; the grid-convergence \
             substitution in block_mesh_dict is stale"
            .to_string()),
    }
}

/// [`build_solver`] on an `n`×`n` mesh generated in-process by this
/// workspace's own `blockMesh` (`outram_foam_mesh::block_mesh`).
pub fn build_solver_grid(case_dir: &Path, n: usize, nu: f64, end_time: f64, dt: f64) -> Result<PimpleFoam, String> {
    let dict = match block_mesh_dict(case_dir, n) {
        Ok(d) => d,
        Err(e) => return Err(e),
    };
    let poly = match outram_foam_mesh::block_mesh::block_mesh(&dict) {
        Ok(p) => p,
        Err(e) => return Err(format!("blockMesh failed for {n}×{n}: {e}")),
    };
    let mesh = match poly.to_fv_mesh() {
        Ok(m) => Arc::new(m),
        Err(e) => return Err(format!("to_fv_mesh failed for {n}×{n}: {e}")),
    };
    if mesh.n_cells != n * n {
        return Err(format!("generated {n}×{n} mesh has {} cells, expected {}", mesh.n_cells, n * n));
    }
    build_solver(case_dir, mesh, nu, end_time, dt)
}

/// The `U_x` profile along the vertical centreline (`x = L/2`) of an
/// `nx`×`nx` cavity, as `(y/L, U_x/U_lid)` pairs sorted by `y/L`.
///
/// For an even `nx` the centreline falls between the two central columns of
/// cell centres, so the two straddling cells in each row are averaged (linear
/// interpolation to `x = L/2`); for an odd `nx` one column lies on it and is
/// taken directly. The `dx·0.9` band captures the straddling pair when even
/// and only the exact column when odd. Works on raw slices, so it samples a
/// solver field and a reference field alike.
pub fn centreline_ux_profile_n(centres: &[Vector3], u: &[Vector3], nx: usize) -> Vec<(f64, f64)> {
    let dx = L / nx as f64; // cell width
    let x_mid = L / 2.0;

    // Group the central column(s) by y, averaging U_x per row.
    let mut rows: Vec<(f64, f64, usize)> = Vec::new(); // (y, sum Ux, count)
    for (c, centre) in centres.iter().enumerate() {
        if (centre.x - x_mid).abs() < dx * 0.9 {
            let y = centre.y;
            if let Some(r) = rows.iter_mut().find(|(ry, _, _)| (ry - &y).abs() < dx * 0.25) {
                r.1 += u[c].x;
                r.2 += 1;
            } else {
                rows.push((y, u[c].x, 1));
            }
        }
    }
    rows.sort_by(|a, b| match a.0.partial_cmp(&b.0) {
        Some(order) => order,
        // A NaN cell centre is a broken mesh; there is no profile to give.
        None => panic!("cell centre y is NaN ({} vs {})", a.0, b.0),
    });
    rows.into_iter().map(|(y, sum, n)| (y / L, sum / n as f64 / U_LID)).collect()
}

/// Linear interpolation of `U_x/U_lid` at `y/L` in a sorted profile, with the
/// no-slip wall (`y/L = 0 → 0`) and the moving lid (`y/L = 1 → 1`) as exact
/// end points outside the cell-centre range.
pub fn interp_ux(profile: &[(f64, f64)], y_over_l: f64) -> f64 {
    if y_over_l <= 0.0 {
        return 0.0; // bottom wall
    }
    if y_over_l >= 1.0 {
        return 1.0; // moving lid
    }
    // Anchor the ends with the physical wall/lid values so points below the
    // first cell centre or above the last interpolate against the true BC.
    let lo = (0.0, 0.0);
    let hi = (1.0, 1.0);
    let mut left = lo;
    let mut right = hi;
    for &(y, ux) in profile {
        if y <= y_over_l && y >= left.0 {
            left = (y, ux);
        }
        if y >= y_over_l && y <= right.0 {
            right = (y, ux);
        }
    }
    if (right.0 - left.0).abs() < 1e-12 {
        return left.1;
    }
    let t = (y_over_l - left.0) / (right.0 - left.0);
    left.1 + t * (right.1 - left.1)
}

/// One grid of [`run_grid`].
#[derive(Debug, Clone)]
pub struct GridRun {
    /// The centreline profile, as [`centreline_ux_profile_n`] gives it.
    pub profile: Vec<(f64, f64)>,
    /// `max |U_x − Ghia|` over the 17 stations.
    pub max_abs_err: f64,
    /// RMS of the same.
    pub rms_err: f64,
    /// `y_over_L,ghia_ux,rust_ux,abs_err` rows, for the caller to write.
    pub csv: String,
}

/// The Re = 100 cavity (ν = 1e-3) run to steady state (t = 12 s, ≈120 lid
/// transits) on an `n`×`n` mesh, compared with Ghia.
///
/// `dt` is set per grid to hold the Courant number at 0.8, so the temporal
/// resolution refines with the spatial one and a measured order is not
/// polluted by a fixed step becoming relatively coarser.
pub fn run_grid(case_dir: &Path, n: usize) -> Result<GridRun, String> {
    const NU_RE100: f64 = 1e-3; // Re = U_LID·L/ν = 1·0.1/1e-3 = 100
    const END_TIME: f64 = 12.0; // ≈120 lid transits — well into steady state
    const CO_TARGET: f64 = 0.8;

    let dx = L / n as f64;
    let dt = CO_TARGET * dx / U_LID;
    let mut solver = match build_solver_grid(case_dir, n, NU_RE100, END_TIME, dt) {
        Ok(s) => s,
        Err(e) => return Err(e),
    };
    match solver.run() {
        Ok(_) => {}
        Err(e) => return Err(format!("{n}×{n} run failed: {e}")),
    }

    let n_nonfinite = solver
        .u
        .internal
        .as_slice()
        .iter()
        .filter(|v| !(v.x.is_finite() && v.y.is_finite() && v.z.is_finite()))
        .count();
    if n_nonfinite != 0 {
        return Err(format!("{n}×{n} solver produced {n_nonfinite} non-finite cells (diverged)"));
    }

    let profile = centreline_ux_profile_n(&solver.mesh.cell_centres, solver.u.internal.as_slice(), n);

    let mut max_abs_err = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    let mut csv = String::from("y_over_L,ghia_ux,rust_ux,abs_err\n");
    for (y, ux_ref) in GHIA_Y.iter().zip(GHIA_UX.iter()) {
        let ux = interp_ux(&profile, *y);
        let err = (ux - ux_ref).abs();
        max_abs_err = max_abs_err.max(err);
        sum_sq += err * err;
        csv.push_str(&format!("{y:.4},{ux_ref:+.5},{ux:+.5},{err:.5}\n"));
    }
    let rms_err = (sum_sq / GHIA_UX.len() as f64).sqrt();
    Ok(GridRun { profile, max_abs_err, rms_err, csv })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interpolation's end points are the wall and the lid, and it is
    /// linear between profile points (the tutorial tests reach the rest).
    #[test]
    fn interp_ux_uses_the_wall_and_the_lid() {
        let profile = [(0.25, -0.2), (0.75, 0.4)];
        assert_eq!(interp_ux(&profile, 0.0), 0.0);
        assert_eq!(interp_ux(&profile, 1.0), 1.0);
        // `-0.2 + 0.6*0.5` is 0.10000000000000003 in f64; the earlier `assert_eq!`
        // against 0.1 could never pass (CORRECTED 2026-12-18).
        assert!((interp_ux(&profile, 0.5) - 0.1).abs() < 1e-15);
        assert!((interp_ux(&profile, 0.125) - (-0.1)).abs() < 1e-15);
    }
}
