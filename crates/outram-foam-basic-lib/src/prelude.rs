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

/// Convenience re-export of the most commonly used types and functions.
///
/// ```rust
/// use outram_foam_basic_lib::prelude::*;
/// ```
///
/// # What's included
///
/// **Primitives** (Layer 1a)
/// - Scalar constants: `SMALL`, `VSMALL`, `GREAT`, `VGREAT`, `ROOT_SMALL`, `ROOT_VSMALL`
/// - Types: `Vector3`, `Tensor`, `SymmTensor`, `SphericalTensor`
///
/// **Polynomial algebra** (Layers 1c + 1d)
/// - Root types: `RootType`, `Roots`
/// - Equation solvers: `LinearEqn`, `QuadraticEqn`, `CubicEqn`
/// - Function evaluation: `Polynomial`
///
/// **Math special functions** (Layer 1g)
/// - `erf_inv`, `inc_gamma_ratio_p`, `inc_gamma_ratio_q`, `inc_gamma_p`, `inc_gamma_q`, `inv_inc_gamma`
///
/// **Specie-level thermophysics** (Layer 1h)
/// - Custom quantity: `Compressibility` (ψ = ∂ρ/∂p|T, s²/m²)
/// - EOS traits/types: `EquationOfState`, `PerfectGas`, `RhoConst`
/// - Thermo traits/types: `ThermoModel`, `HConstThermo`, `JanafThermo`
/// - Transport traits/types: `TransportModel`, `ConstTransport`, `SutherlandTransport`
// --- Primitive scalars ---
#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub use crate::primitives::{GREAT, ROOT_GREAT, ROOT_SMALL, ROOT_VSMALL, SMALL, VGREAT, VSMALL};

// --- Primitive tensor types ---
pub use crate::primitives::{SphericalTensor, SymmTensor, Tensor, Vector3};

// --- Spectral decomposition (Layer 1a) ---
pub use crate::primitives::{
    eigen_values, eigen_values_checked, eigen_values_symm, eigen_vectors, eigen_vectors_symm,
    eigen_vectors_symm_with, eigen_vectors_with,
};

// --- Polynomial algebra ---
pub use crate::polynomial::{CubicEqn, LinearEqn, Polynomial, QuadraticEqn, RootType, Roots};

// --- Math special functions ---
pub use crate::math::{
    erf_inv, inc_gamma_p, inc_gamma_q, inc_gamma_ratio_p, inc_gamma_ratio_q, inv_inc_gamma,
};

// --- Dense matrices (Layer 1b) ---
pub use crate::matrix::{MatrixError, SquareMatrix};

// --- ODE solvers (Layer 1e) ---
pub use crate::ode::{
    DynSystemIntegrator, Euler, NoTypedSystem, OdeError, OdeIntegrator, OdeSolver, OdeSolverConfig,
    OdeSystem, Rkf45, Rosenbrock23, SharedOdeSystem, TypedStateIntegrator,
};

// --- Interpolation (Layer 1f) ---
pub use crate::interpolation::{interpolate_spline_xy, interpolate_xy};

// --- Specie-level thermophysics (Layer 1h) ---
pub use crate::thermophysics::constants::GasConstant;
pub use crate::thermophysics::eos::*;
pub use crate::thermophysics::error::ThermoError;
pub use crate::thermophysics::quantities::Compressibility;
pub use crate::thermophysics::reaction_rate::*;
pub use crate::thermophysics::table::{IntegratedNonUniformTable, NonUniformTable};
pub use crate::thermophysics::thermo::*;
pub use crate::thermophysics::transport::*;

// --- Fields (Layer 2) ---
pub use crate::fields::{
    BoundaryCondition, Field, PatchField, SurfaceField, SurfaceScalarField, SurfaceVectorField,
    VolField, VolScalarField, VolSymmTensorField, VolTensorField, VolVectorField,
};

// --- Mesh (Layer 2) ---
pub use crate::mesh::{
    AmiCoupling, AmiOverlap, AmiWeight, BoundaryPatch, CyclicCoupling, FvMesh, FvMeshBuilder,
    MeshError, PatchKind, RegionInterface,
};

// --- AMI (arbitrary mesh interface) overlap weighting ---
pub use crate::mesh::ami::overlap_weights_1d;
pub use crate::mesh::face_area_weight_ami::{
    face_area_weight_ami, AmiAreaNormalisation, AmiError, AmiPatchGeometry, AmiPatchPlacement,
    AmiPatchSide, AmiTriangulationMode, AmiWarning, FaceAreaWeightAmiOptions,
    FaceAreaWeightAmiResult,
};

// --- Sparse linear system (Layer 2) ---
pub use crate::ldu_matrix::{FvMatrix, FvVectorMatrix, LduMatrix, SolverPerformance, SolverSettings};

// --- FV operators (Layer 3) ---
pub use crate::fv_operators::{adjust_phi, fvc, fvm};
pub use crate::fv_operators::les_filter::{
    simple_filter, surface_integrate, surface_sum, AnisotropicFilter, FilterValue, LaplaceFilter,
    LesFilter,
};

// --- KNP central-upwind face flux (rhoCentralFoam kernel, Layer 3) ---
pub use crate::fv_operators::fvc::central_upwind::{KnpFaceFlux, KnpFaceState, KnpWaveSpeeds};

// --- Non-orthogonal (mesh-quality) correction for the Laplacian ---
pub use crate::fv_operators::fvc::{
    grad_least_squares, grad_least_squares_face_centre, linear_upwind, linear_upwind_with_grad,
    non_orth_correction_vectors, sn_grad_corrected, sn_grad_correction_with_grad,
};
pub use crate::fv_operators::fvm::{
    laplacian_corrected, laplacian_corrected_face_centre, max_non_orthogonality_deg, non_ortho_geometry, non_ortho_geometry_port_original,
    solve_laplacian_non_orthogonal, NonOrthoGeometry, NonOrthoScheme,
};

// --- Optional equation sources, OpenFOAM `fvOptions` / `fvModels` (Layer 3) ---
pub use crate::fv_options::{
    CellSelection, EquationField, FvModel, FvModels, MomentumEquationForm, SemiImplicitSource,
    SolidificationMelting, SolidificationMeltingCoefficients, SolidificationPorosity,
    SourceContribution, TemperatureTable, VofSolidificationMelting,
};

// --- Field-level tensor algebra (tr/symm/two_symm/dev/dev2 on vol fields) ---
pub use crate::fields::vol_field_algebra;

// --- Field-level fluid thermodynamics (Layer 4) ---
pub use crate::fluid_thermo::{ConstSolidThermo, FluidThermo, PsiThermo, RhoThermo, SolidThermo};

// --- LDU solvers ---
pub use crate::ldu_matrix::{conjugate_gradient, gamg, gauss_seidel, gauss_seidel_upstream, pcg_openfoam, pcg_openfoam_rel, sym_gauss_seidel, sym_gauss_seidel_rel};
pub use crate::ldu_matrix::{face_area_pair_weights, gamg_openfoam, GamgAgglomeration, GamgError, GamgLevel};
pub use crate::ldu_matrix::{pbicgstab_dilu, PbicgstabDiluPerformance, PbicgstabDiluSettings};

// --- FvMatrix/FvVectorMatrix bridge onto the asymmetric Krylov solvers ---
pub use crate::ldu_matrix::{
    krylov_solve, krylov_solve_prepared, KrylovMethod, KrylovOptions, PreconditionerKind,
};

// --- Asymmetric Krylov solvers + preconditioners ---
pub use crate::krylov::{
    bicgstab, bicgstab_prepared, gmres, gmres_prepared, Ilu0Preconditioner, JacobiPreconditioner,
    KrylovResult, KrylovSettings, Preconditioner,
};

// -- Interface ---
//
// Basically, OpenFOAM primitives aren't easy to use.
// But I want some functions that can help construct and use them
pub use crate::interface;

// Steady heat conduction with an energy balance (gh:#949)
pub use crate::steady_conduction::{
    radial_mesh, voxel_mesh, ConductionMesh, EnergyBalance, PatchCondition, RadialClosedForm,
    RadialGeometry, RadialLayer, RadialShell, SteadyConductionError, SteadyConductionProblem,
    SteadyConductionSettings, SteadyConductionSolution, ThermalBoundary, VoxelGrid, VoxelMesh,
};

// TVD flux limiters (translated from OpenFOAM limitedSchemes)
pub use crate::limiters::FluxLimiter;

// --- Hybrid execution backend (dispatch only, no kernels) ---
//
// `ComputeBackend::Serial` is always available and is the oracle every other
// backend is verified against; `CpuMulti` needs the `parallel` feature and
// `Gpu` the `gpu` feature plus an actual adapter. `select_backend` is the one
// named policy function that decides between them.
pub use crate::compute::{
    gpu_adapter_present, select_backend, ComputeBackend, ThreadCount, CPU_MULTI_MIN_WORK_ITEMS,
    GPU_MIN_WORK_ITEMS,
};

// --- Parallel field algebra: policy items ONLY ---
//
// The kernels themselves (`add`, `sub`, `sum`, `min`, `max`, `scale`, `dot`,
// ...) are deliberately NOT re-exported here: those names would collide on
// sight with `std` and with `ldu_matrix::parallel`. Call them path-qualified,
// e.g. `fields::parallel::add(backend, &a, &b)`.
pub use crate::fields::parallel::{
    field_parallel_crossover, should_parallelise, FIELD_PARALLEL_CROSSOVER, REDUCTION_CHUNK,
};

// --- Hybrid LDU sparse matrix-vector product + Krylov vector operations ---
//
// `HybridLdu` carries the cell-gather topology that makes the parallel SpMV
// bit-for-bit identical to the serial oracle. The free vecops are exported
// under `ldu_` prefixes here because bare `dot`/`axpy` would read ambiguously
// beside `fields::parallel`'s reductions; call them path-qualified if the
// prefix is unwanted.
pub use crate::ldu_matrix::parallel::{
    axpy as ldu_axpy, dot as ldu_dot, norm_l1 as ldu_norm_l1, norm_l2 as ldu_norm_l2,
    scale as ldu_scale, spmv_backend_for, vecop_backend_for, HybridLdu, LduTopology, CELL_BLOCK,
    REDUCTION_BLOCK, SPMV_MIN_CELLS, VECOP_MIN_ELEMENTS,
};

// --- Batched root finding on the hybrid backend (Layer 1) ---
pub use crate::math::parallel::{
    cubic_roots_batch, linear_roots_batch, poly_roots_backend_for, quadratic_roots_batch,
    root_batch_backend_for, solve_bracketed_batch, solve_newton_batch, RootBatch, RootBatchFailure,
    RootMethod, RootProblem, RootSettings, RootSolution, RootStatus,
};

// --- Batched 1-D golden-section extremum search (Layer 1) ---
//
// Generalised from `tampines-steam-tables`' choked-flow `golden_section_max_g`
// rather than written afresh. `Sense` exists because the production caller
// MAXIMISES, and negating internally would flip the sign of returned values
// under the caller's feet.
pub use crate::math::minimise::{
    golden_section_batch, minimise_backend_for, MinBatch, MinBatchFailure, MinProblem, MinSettings,
    MinSolution, MinStatus, Sense, GOLDEN_RATIO, MINIMISE_BATCH_MIN_PROBLEMS, SQRT_EPSILON,
};

// --- Batched numerical integration on the hybrid backend (Layer 1) ---
//
// ODE ensembles (N independent IVPs) and batched quadrature (N independent
// definite integrals). `MAX_ADAPTIVE_DEPTH` is deliberately not re-exported —
// it is an internal safety ceiling, not a tuning knob.
pub use crate::ode::parallel::{
    adaptive_quadrature_batch, ensemble_backend_for, integrate_ensemble, integrate_ensemble_mixed,
    quadrature_backend_for, quadrature_batch, AdaptiveSettings, GaussOrder, OdeEnsemble,
    OdeEnsembleFailure, OdeLane, OdeLaneSolution, OdeLaneStatus, QuadratureBatch,
    QuadratureBatchFailure, QuadratureInterval, QuadratureRule, QuadratureSolution,
    QuadratureStatus, ODE_ENSEMBLE_MIN_LANES, QUADRATURE_MIN_INTERVALS,
};

// --- Finite differences and batched Jacobians on the hybrid backend (Layer 1) ---
//
// `NumericalJacobian` supplies `OdeSystem::jacobian` numerically, so
// `Rosenbrock23` runs on a system that has not hand-coded one — the default
// impl of that method panics.
pub use crate::math::differentiate::{
    derivative, derivative_backend_for, derivative_batch, jacobian, jacobian_batch,
    jacobian_batch_backend_for, jacobian_column_backend_for, ode_system_jacobian, DerivativeBatch,
    DerivativeSolution, DiffBatchFailure, DiffScheme, DiffSettings, DiffStatus, JacobianBatch,
    JacobianSolution, NumericalJacobian, CBRT_EPSILON, DERIVATIVE_BATCH_MIN_POINTS,
    FIFTH_ROOT_EPSILON, JACOBIAN_BATCH_MIN_PROBLEMS, JACOBIAN_COLUMN_MIN_DIMENSION,
};

// --- viewFactor surface radiation (Layer 4, gh:#1529) ---
pub use crate::view_factor_radiation::{
    parse_label_list_list, parse_scalar_list_list, GreyDiffusiveViewFactorPatch, ViewFactorError,
    ViewFactorModel, ViewFactorPatch, ViewFactorSolution,
};

// --- viewFactorsGen generator (Layer 4, gh:#1540) ---
pub use crate::view_factor_generation::{
    format_g17, generate_view_factors, trace_candidate_rays, write_label_list_list_file,
    write_map_dist_file, write_scalar_list_list_file, GeneratedViewFactors, RayFirstHit,
    ViewFactorGenInput, ViewFactorGenSettings,
};
pub use crate::esi_octree::{LineHit, LineShapes, NearestShapes, Octree, OctreeShapes, TreeBox};

// --- P1 thermal radiation (Layer 4, gh:#1379) ---
pub use crate::radiation::{
    stefan_boltzmann_esi_v2506, ConstantAbsorptionEmission, P1Model, P1PatchModel, P1Solution,
};
