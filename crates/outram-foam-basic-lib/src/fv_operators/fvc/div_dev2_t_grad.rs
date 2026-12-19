// SPDX-License-Identifier: GPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
// Derived from OpenFOAM (www.openfoam.com) v2506
//   src/TurbulenceModels/turbulenceModels/linearViscousStress/linearViscousStress.C
//   src/finiteVolume/finiteVolume/gradSchemes/gaussGrad/gaussGrad.C
//   src/finiteVolume/finiteVolume/divSchemes/gaussDivScheme/gaussDivScheme.C
//   src/finiteVolume/finiteVolume/fvc/fvcSurfaceIntegrate.C
//   src/finiteVolume/fvMesh/fvPatches/fvPatch/fvPatch.C (`delta`, `nf`)
//   src/finiteVolume/fvMesh/fvGeometryScheme/basic/basicFvGeometryScheme.C
// Copyright (C) 2011-2017 OpenFOAM Foundation
// Copyright (C) 2016-2025 OpenCFD Ltd.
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

//! The explicit part of the linear viscous stress:
//! `fvc::div(nuEff*dev2(T(fvc::grad(U))))`, in upstream's operation order.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use super::{grad_vec, linear_weight};
use crate::fields::boundary::bc::{BoundaryCondition, PatchField};
use crate::fields::field::Field;
use crate::fields::vol_field::{VolScalarField, VolVectorField};
use crate::mesh::fv_mesh::PatchKind;
use crate::primitives::{Tensor, Vector3};

/// `fvc::div(nuEff*dev2(T(fvc::grad(U))))` with `Gauss linear` gradient,
/// `Gauss linear` divergence and linear interpolation: the explicit term of
/// upstream `linearViscousStress::divDevRhoReff` (laminar `Stokes` and every
/// eddy-viscosity model), returned per unit volume (`surfaceIntegrate`).
///
/// Operation order follows OpenFOAM.com v2506 so that the result can be
/// bit-identical to upstream (gh:#1363, ESI `pimpleFoam` cavity):
///
/// - cell gradient: [`grad_vec`] (`gaussGrad::gradf`);
/// - boundary gradient on every non-coupled, non-`empty` patch:
///   `gaussGrad::correctBoundaryConditions`,
///   `g_b = g_P + n*(snGrad(U) - (n & g_P))` with `n = Sf/|Sf|`,
///   `snGrad(U) = deltaCoeff*(U_b - U_P)` and the boundary
///   `deltaCoeff = 1/|n*(n & (Cf - C_P))|` (`fvPatch::delta`,
///   `basicFvGeometryScheme::makeDeltaCoeffs`);
/// - `B = nuEff*dev2(T(g))` per cell and per boundary face, with the boundary
///   value of `nu_eff` on boundary faces (on a zero-gradient patch, of `U` or
///   of `nu_eff`, the owner cell's value, as upstream evaluates it);
/// - face value `w*(B_P - B_N) + B_N`, face flux `Sf & B_f`
///   (`dotInterpolate`); owner `+=`, neighbour `-=`, then boundary faces
///   patch by patch; finally `/= V` (`surfaceIntegrate` divides).
///
/// An `empty` patch has a zero-sized field upstream and contributes nothing.
/// Cyclic patches are not handled (the function is for the wall-bounded
/// cases this port compares; a cyclic patch is treated like a wall, which is
/// not upstream).
///
/// The same term exists in `outram-foam-multiphase`'s
/// `two_fluid_pimple_esi::explicit_stress_div` (walls only, multiplies by
/// `1/V`) and in `outram-foam-turbulence-lib`'s laminar and RAS models
/// (internal faces only); those copies are left unchanged here because their
/// pinned numbers depend on them.
pub fn div_dev2_t_grad(u: &VolVectorField, nu_eff: &VolScalarField) -> VolVectorField {
    let mesh = &u.mesh;
    let n = mesh.n_cells;
    let grad = grad_vec(u);
    let b: Vec<Tensor> = (0..n)
        .map(|c| grad.internal[c].transpose().dev2() * nu_eff.internal[c])
        .collect();
    let mut d = vec![Vector3::ZERO; n];
    for f in 0..mesh.n_internal_faces {
        let w = linear_weight(mesh, f);
        let (o, nb) = (mesh.owner[f], mesh.neighbour[f]);
        let face = (b[o] - b[nb]) * w + b[nb];
        let flux = Tensor::vec_mat(mesh.face_area_vectors[f], face);
        d[o] += flux;
        d[nb] -= flux;
    }
    for (pi, patch) in mesh.patches.iter().enumerate() {
        if patch.kind == PatchKind::Empty {
            continue;
        }
        for local in 0..patch.size {
            let gf = patch.start + local;
            let c = mesh.owner[gf];
            let sf = mesh.face_area_vectors[gf];
            let nhat = sf / sf.mag();
            let delta = nhat * nhat.dot(mesh.face_centres[gf] - mesh.cell_centres[c]);
            let delta_coeff = 1.0 / delta.mag();
            // a zero-gradient patch's value is the owner value upstream
            // (`zeroGradientFvPatchField::evaluate`); this crate does not
            // always store it in `values`.
            let u_b = match u.boundary[pi].bc {
                BoundaryCondition::ZeroGradient => u.internal[c],
                _ => u.boundary[pi].values[local],
            };
            let nu_b = match nu_eff.boundary[pi].bc {
                BoundaryCondition::ZeroGradient => nu_eff.internal[c],
                _ => nu_eff.boundary[pi].values[local],
            };
            let sn_grad = (u_b - u.internal[c]) * delta_coeff;
            let g_p = grad.internal[c];
            let g_b = g_p + nhat * (sn_grad - Tensor::vec_mat(nhat, g_p));
            let b_b = g_b.transpose().dev2() * nu_b;
            d[c] += Tensor::vec_mat(sf, b_b);
        }
    }
    let boundary = mesh.patches.iter().map(|p| PatchField::zero_gradient_vec(p.size)).collect();
    VolVectorField::new(
        crate::fv_operators::naming::derived_name("div", "(nuEff*dev2(T(grad(U))))"),
        u.mesh.clone(),
        Field::from_fn(n, |c| d[c] / mesh.cell_volumes[c]),
        boundary,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{line_mesh, LineEnd};

    fn field(mesh: &alloc::sync::Arc<crate::mesh::fv_mesh::FvMesh>, f: impl Fn(f64) -> f64) -> VolVectorField {
        let vals: Vec<Vector3> = (0..mesh.n_cells).map(|c| Vector3::new(f(mesh.cell_centres[c].x), 0.0, 0.0)).collect();
        let bnd: Vec<PatchField<Vector3>> = mesh
            .patches
            .iter()
            .map(|p| PatchField::fixed_value_vec(p.size, Vector3::new(f(mesh.face_centres[p.start].x), 0.0, 0.0)))
            .collect();
        VolVectorField::new("U", mesh.clone(), Field::new(vals), bnd)
    }

    /// 1-D compression `u = (u(x), 0, 0)`: `dev2(T(grad U))` has `xx`
    /// component `u'(x) - 2/3 u'(x) = u'/3`, so the x-divergence is
    /// `nu * u''/3`. A linear `u` gives exactly zero (the corrected wall
    /// gradient equals the cell gradient); `u = x^2` on unit cells gives
    /// `nu*2/3` in interior cells, which the Gauss sum reproduces exactly.
    #[test]
    fn linear_gives_zero_and_quadratic_gives_two_thirds_nu() {
        let mesh = line_mesh(6, LineEnd::wall("left"), LineEnd::wall("right"), 1.0);
        let nu = VolScalarField::uniform("nu", mesh.clone(), 0.5);
        let d = div_dev2_t_grad(&field(&mesh, |x| 3.0 * x + 1.0), &nu);
        assert!(d.internal.iter().all(|v| v.x.abs() < 1e-14 && v.y == 0.0), "{:?}", d.internal);
        let d = div_dev2_t_grad(&field(&mesh, |x| x * x), &nu);
        for c in 2..4 {
            assert!((d.internal[c].x - 0.5 * 2.0 / 3.0).abs() < 1e-13, "cell {c}: {:?}", d.internal[c]);
        }
    }
}
