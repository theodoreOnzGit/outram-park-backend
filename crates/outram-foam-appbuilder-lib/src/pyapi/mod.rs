// SPDX-License-Identifier: AGPL-3.0-only

//! **One Rust setup for an OpenFOAM case**, modelled on OpenMC's Python API
//! (gh:#2260). Research, education and V&V only.
//!
//! [`PimpleFoamModel`] holds the mesh, the fields, the viscosity and the three
//! `system/` dictionaries, as `openmc.Model` holds geometry, materials and
//! settings. It goes two ways:
//!
//! - **file route:** [`PimpleFoamModel::export_to_case`] writes an OpenFOAM
//!   case that upstream ESI v2506 `blockMesh` + `pimpleFoam` run unchanged,
//!   and [`PimpleFoamModel::from_case`] reads it back;
//! - **direct route:** [`PimpleFoamModel::run`] builds the solver in memory,
//!   writing nothing.
//!
//! Both routes build the mesh and fields with the same functions, and the
//! solver is [`PimpleFoam::step`] (the ESI v2506 path, gh:#2148).
//!
//! **Anything not supported is an error**, on export and on import, never a
//! silent default. Supported: one or more `hex` blocks with straight edges and
//! simple grading; `U` patches `fixedValue`, `noSlip`, `zeroGradient`,
//! `empty`; `p` patches `fixedValue`, `zeroGradient`, `empty`; uniform initial
//! fields; Newtonian laminar (`Stokes`); the schemes and solvers the ESI step
//! accepts. `pRefCell` and `pRefValue` are 0.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

mod export;
mod genfoam;
#[cfg(feature = "std")]
mod genfoam_import;
#[cfg(feature = "std")]
pub(crate) mod import;
mod run;

pub use genfoam::{FluxBc, GeNFoamDiffusionModel, GeNFoamResult};

use crate::error::AppBuilderError;
use crate::io::control_dict::{ControlDict, StartControl, StopControl, WriteControl};
use crate::io::fv_schemes::{DivScheme, FvSchemes, LaplacianScheme};
use crate::io::fv_solution::{FvSolution, LinearSolverConfig, LinearSolverType};

/// Boundary type of a mesh patch (`blockMeshDict` `boundary` entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchType {
    /// `wall`.
    Wall,
    /// `patch`.
    Patch,
    /// `empty` (the unsolved direction of a 2-D case).
    Empty,
}

/// One `hex` block: eight vertex indices, cell counts and `simpleGrading`.
#[derive(Debug, Clone, PartialEq)]
pub struct HexBlock {
    /// Vertex indices in OpenFOAM's `hex` order.
    pub vertices: [usize; 8],
    /// Cells along the block's three directions.
    pub cells: [usize; 3],
    /// `simpleGrading` expansion ratios (1 is uniform).
    pub grading: [f64; 3],
    /// The block's cell zone.
    pub zone: Option<String>,
}

/// One named boundary patch, as a list of block faces.
#[derive(Debug, Clone, PartialEq)]
pub struct Patch {
    /// Patch name.
    pub name: String,
    /// Patch type.
    pub patch_type: PatchType,
    /// Block faces, each four vertex indices.
    pub faces: Vec<[usize; 4]>,
}

/// A `blockMesh` description.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockMesh {
    /// `scale`: metres per vertex unit.
    pub scale: f64,
    /// Vertex coordinates.
    pub vertices: Vec<[f64; 3]>,
    /// Blocks.
    pub blocks: Vec<HexBlock>,
    /// Boundary patches.
    pub patches: Vec<Patch>,
}

/// A velocity boundary condition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VelocityBc {
    /// `fixedValue` [m/s].
    FixedValue([f64; 3]),
    /// `noSlip`.
    NoSlip,
    /// `zeroGradient`.
    ZeroGradient,
    /// `empty`.
    Empty,
}

/// A kinematic-pressure boundary condition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PressureBc {
    /// `fixedValue` [m2/s2].
    FixedValue(f64),
    /// `zeroGradient`.
    ZeroGradient,
    /// `empty`.
    Empty,
}

/// `0/U`: a uniform initial velocity and one condition per patch.
#[derive(Debug, Clone, PartialEq)]
pub struct Velocity {
    /// Uniform initial value [m/s].
    pub internal: [f64; 3],
    /// Patch name and condition.
    pub boundary: Vec<(String, VelocityBc)>,
}

/// `0/p`: a uniform initial kinematic pressure and one condition per patch.
#[derive(Debug, Clone, PartialEq)]
pub struct Pressure {
    /// Uniform initial value [m2/s2].
    pub internal: f64,
    /// Patch name and condition.
    pub boundary: Vec<(String, PressureBc)>,
}

/// An incompressible laminar `pimpleFoam` case. See the module documentation.
#[derive(Debug, Clone)]
pub struct PimpleFoamModel {
    /// `system/blockMeshDict`.
    pub mesh: BlockMesh,
    /// `0/U`.
    pub u: Velocity,
    /// `0/p`.
    pub p: Pressure,
    /// Kinematic viscosity [m2/s] (`constant/transportProperties`).
    pub nu: f64,
    /// `system/controlDict`.
    pub control: ControlDict,
    /// `system/fvSchemes`.
    pub schemes: FvSchemes,
    /// `system/fvSolution`.
    pub solution: FvSolution,
}

/// An unsupported-model error.
pub(crate) fn unsupported(reason: &'static str) -> AppBuilderError {
    AppBuilderError::UnsupportedScheme { family: "pyapi", scheme: String::from("case"), reason }
}

/// `PCG`/`DIC` controls for a pressure entry of `fvSolution` `solvers`.
#[must_use]
pub fn pcg_dic(tolerance: f64, rel_tol: f64, max_iter: usize) -> LinearSolverConfig {
    LinearSolverConfig {
        solver: LinearSolverType::Pcg,
        preconditioner: Some(String::from("DIC")),
        tolerance,
        rel_tol,
        max_iter,
        smoother: None,
        n_sweep: 1,
    }
}

/// `smoothSolver`/`symGaussSeidel` controls for a velocity entry.
#[must_use]
pub fn sym_gauss_seidel(tolerance: f64, rel_tol: f64, max_iter: usize) -> LinearSolverConfig {
    LinearSolverConfig {
        solver: LinearSolverType::SmoothSolver,
        preconditioner: None,
        tolerance,
        rel_tol,
        max_iter,
        smoother: Some(String::from("symGaussSeidel")),
        n_sweep: 1,
    }
}

impl PimpleFoamModel {
    /// The lid-driven cavity of the gh:#1363 parity case: 20 x 20 x 1 cells on
    /// a 0.1 m square, lid at 1 m/s, `nu` = 0.01 m2/s, `deltaT` 0.005 s to
    /// 0.5 s, Euler, `Gauss linear`, orthogonal, PISO with two correctors and
    /// every solver at tolerance 1e-14.
    #[must_use]
    pub fn lid_driven_cavity() -> Self {
        let patch = |name: &str, patch_type, faces: &[[usize; 4]]| Patch {
            name: String::from(name),
            patch_type,
            faces: faces.to_vec(),
        };
        let mesh = BlockMesh {
            scale: 0.1,
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 0.1],
                [1.0, 0.0, 0.1],
                [1.0, 1.0, 0.1],
                [0.0, 1.0, 0.1],
            ],
            blocks: vec![HexBlock { vertices: [0, 1, 2, 3, 4, 5, 6, 7], cells: [20, 20, 1], grading: [1.0; 3], zone: None }],
            patches: vec![
                patch("movingWall", PatchType::Wall, &[[3, 7, 6, 2]]),
                patch("fixedWalls", PatchType::Wall, &[[0, 4, 7, 3], [2, 6, 5, 1], [1, 5, 4, 0]]),
                patch("frontAndBack", PatchType::Empty, &[[0, 3, 2, 1], [4, 5, 6, 7]]),
            ],
        };
        let name = |s: &str| String::from(s);
        let u = Velocity {
            internal: [0.0; 3],
            boundary: vec![
                (name("movingWall"), VelocityBc::FixedValue([1.0, 0.0, 0.0])),
                (name("fixedWalls"), VelocityBc::NoSlip),
                (name("frontAndBack"), VelocityBc::Empty),
            ],
        };
        let p = Pressure {
            internal: 0.0,
            boundary: vec![
                (name("movingWall"), PressureBc::ZeroGradient),
                (name("fixedWalls"), PressureBc::ZeroGradient),
                (name("frontAndBack"), PressureBc::Empty),
            ],
        };
        let control = ControlDict {
            application: name("pimpleFoam"),
            start: StartControl::StartTime(0.0),
            stop: StopControl::EndTime(0.5),
            delta_t: 0.005,
            write_control: WriteControl::TimeStep(1),
            write_precision: 17,
            ..ControlDict::default()
        };
        let mut schemes = FvSchemes::default();
        schemes.default_div = DivScheme::GaussLinear;
        schemes.default_laplacian = LaplacianScheme::GaussLinearOrthogonal;
        schemes.default_sn_grad = crate::io::fv_schemes::SnGradScheme::Uncorrected;
        let mut solution = FvSolution::default();
        solution.solvers.clear();
        for key in ["p", "pFinal"] {
            solution.solvers.insert(name(key), pcg_dic(1e-14, 0.0, 10_000));
        }
        for key in ["U", "UFinal"] {
            solution.solvers.insert(name(key), sym_gauss_seidel(1e-14, 0.0, 10_000));
        }
        solution.pimple.n_outer_correctors = 1;
        solution.pimple.n_correctors = 2;
        Self { mesh, u, p, nu: 0.01, control, schemes, solution }
    }
}
