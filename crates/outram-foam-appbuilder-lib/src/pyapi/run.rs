// SPDX-License-Identifier: AGPL-3.0-only

//! [`PimpleFoamModel`] run through library calls, writing and reading nothing
//! (the direct route, gh:#2264). The file route uses the same functions after
//! [`PimpleFoamModel::from_case`].

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use alloc::sync::Arc;

use outram_foam_basic_lib::fields::boundary::{BoundaryCondition, PatchField};
use outram_foam_basic_lib::mesh::{FvMesh, FvMeshBuilder, PatchKind};
use outram_foam_basic_lib::prelude::{Field, Vector3, VolScalarField, VolVectorField};
use outram_foam_mesh::block_mesh::{Block, BlockMeshDict, Grading, PatchDef};

use super::{unsupported, BlockMesh, PatchType, PimpleFoamModel, PressureBc, VelocityBc};
use crate::error::AppBuilderError;
use crate::io::control_dict::{StartControl, StopControl};
use crate::io::poly_mesh::{compute_cell_geometry, compute_face_geometry};
use crate::solvers::pimple_foam::PimpleFoam;

fn mesh_error(msg: String) -> AppBuilderError {
    AppBuilderError::Parse { file: String::from("blockMesh"), line: 0, msg }
}

/// Cell zones of a mesh: name and cells, in block order.
pub(super) type CellZones = Vec<(String, Vec<usize>)>;

fn block_mesh_dict(m: &BlockMesh) -> BlockMeshDict {
    let kind = |t| match t {
        PatchType::Wall => PatchKind::Wall,
        PatchType::Patch => PatchKind::Patch,
        PatchType::Empty => PatchKind::Empty,
    };
    BlockMeshDict {
        convert_to_meters: m.scale,
        vertices: m.vertices.iter().map(|v| Vector3::new(v[0], v[1], v[2])).collect(),
        blocks: m
            .blocks
            .iter()
            .map(|b| Block {
                vertices: b.vertices,
                cells: b.cells,
                grading: [
                    Grading::Uniform(b.grading[0]),
                    Grading::Uniform(b.grading[1]),
                    Grading::Uniform(b.grading[2]),
                ],
                edge_grading: None,
                zone: b.zone.clone(),
            })
            .collect(),
        patches: m
            .patches
            .iter()
            .map(|p| PatchDef { name: p.name.clone(), kind: kind(p.patch_type), faces: p.faces.clone() })
            .collect(),
        edges: Vec::new(),
        default_patch_name: String::from("defaultFaces"),
        default_patch_kind: PatchKind::Empty,
        fast_merge: false,
        check_face_correspondence: true,
        check_block_face_orientation: true,
        geometry: Default::default(),
        faces: Vec::new(),
    }
}

/// The mesh of `m` and its cell zones.
pub(super) fn fv_mesh_of(m: &BlockMesh) -> Result<(Arc<FvMesh>, CellZones), AppBuilderError> {
    let built = match block_mesh_dict(m).build() {
        Ok(p) => p,
        Err(e) => return Err(mesh_error(e.to_string())),
    };
    let poly = built.to_foam_poly_mesh();
    let points: Vec<[f64; 3]> = poly.points.iter().map(|v| [v.x, v.y, v.z]).collect();
    let faces: Vec<Vec<usize>> = poly.faces.iter().map(|f| f.verts.clone()).collect();
    let owner: Vec<usize> = poly.faces.iter().map(|f| f.owner).collect();
    let neighbour: Vec<usize> = poly.faces.iter().filter_map(|f| f.neighbour).collect();
    let (centres, area_vectors, areas) = match compute_face_geometry(&points, &faces, "blockMesh") {
        Ok(g) => g,
        Err(e) => return Err(e),
    };
    let (volumes, cell_centres) =
        compute_cell_geometry(&centres, &area_vectors, &owner, &neighbour, poly.n_cells);
    match FvMeshBuilder::new()
        .n_cells(poly.n_cells)
        .n_internal_faces(poly.n_internal_faces)
        .owner(owner)
        .neighbour(neighbour)
        .patches(poly.patches.clone())
        .cell_volumes(volumes)
        .cell_centres(cell_centres)
        .face_area_vectors(area_vectors)
        .face_areas(areas)
        .face_centres(centres)
        .build()
    {
        Ok(m) => Ok((Arc::new(m), built.cell_zones)),
        Err(e) => Err(mesh_error(e.to_string())),
    }
}

impl PimpleFoamModel {
    /// The finite-volume mesh: `blockMesh` (the `outram-foam-mesh` port), then
    /// the geometry `pimpleFoam`'s mesh reader derives from points and faces.
    ///
    /// # Errors
    /// A block description `blockMesh` rejects, or an invalid mesh.
    pub fn fv_mesh(&self) -> Result<Arc<FvMesh>, AppBuilderError> {
        fv_mesh_of(&self.mesh).map(|(m, _)| m)
    }

    /// The number of time steps to `endTime`.
    ///
    /// # Errors
    /// A start or stop control other than `startTime`/`endTime`, or a
    /// non-positive `deltaT`.
    pub fn n_steps(&self) -> Result<usize, AppBuilderError> {
        let (StartControl::StartTime(start), StopControl::EndTime(end)) = (&self.control.start, &self.control.stop) else {
            return Err(unsupported("startFrom other than startTime, or stopAt other than endTime"));
        };
        if !(self.control.delta_t > 0.0 && end >= start) {
            return Err(unsupported("deltaT not positive, or endTime before startTime"));
        }
        // upstream runs while t < endTime - deltaT/2
        Ok(((end - start) / self.control.delta_t + 0.5) as usize)
    }

    fn velocity(&self, mesh: &Arc<FvMesh>) -> Result<VolVectorField, AppBuilderError> {
        let mut boundary = Vec::with_capacity(mesh.patches.len());
        for patch in &mesh.patches {
            let Some((_, bc)) = self.u.boundary.iter().find(|(n, _)| *n == patch.name) else {
                return Err(unsupported("a mesh patch with no U condition"));
            };
            let (bc, value) = match bc {
                VelocityBc::FixedValue(v) => {
                    let v = Vector3::new(v[0], v[1], v[2]);
                    (BoundaryCondition::FixedValue(v), v)
                }
                VelocityBc::NoSlip => (BoundaryCondition::FixedValue(Vector3::ZERO), Vector3::ZERO),
                VelocityBc::ZeroGradient => (BoundaryCondition::ZeroGradient, Vector3::ZERO),
                VelocityBc::Empty => (BoundaryCondition::Empty, Vector3::ZERO),
            };
            boundary.push(PatchField { bc, values: Field::uniform(patch.size, value) });
        }
        let v = self.u.internal;
        Ok(VolVectorField::new(
            String::from("U"),
            mesh.clone(),
            Field::new(vec![Vector3::new(v[0], v[1], v[2]); mesh.n_cells]),
            boundary,
        ))
    }

    fn pressure(&self, mesh: &Arc<FvMesh>) -> Result<VolScalarField, AppBuilderError> {
        let mut boundary = Vec::with_capacity(mesh.patches.len());
        for patch in &mesh.patches {
            let Some((_, bc)) = self.p.boundary.iter().find(|(n, _)| *n == patch.name) else {
                return Err(unsupported("a mesh patch with no p condition"));
            };
            let (bc, value) = match bc {
                PressureBc::FixedValue(v) => (BoundaryCondition::FixedValue(*v), *v),
                PressureBc::ZeroGradient => (BoundaryCondition::ZeroGradient, 0.0),
                PressureBc::Empty => (BoundaryCondition::Empty, 0.0),
            };
            boundary.push(PatchField { bc, values: Field::uniform(patch.size, value) });
        }
        Ok(VolScalarField::new(
            String::from("p"),
            mesh.clone(),
            Field::new(vec![self.p.internal; mesh.n_cells]),
            boundary,
        ))
    }

    /// The solver at the initial time.
    ///
    /// # Errors
    /// A mesh or field the model cannot state for the solver.
    pub fn solver(&self) -> Result<PimpleFoam, AppBuilderError> {
        let mesh = match self.fv_mesh() {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let mut s = PimpleFoam::new(mesh.clone(), self.control.clone(), self.schemes.clone(), self.solution.clone());
        s.u = match self.velocity(&mesh) {
            Ok(u) => u,
            Err(e) => return Err(e),
        };
        s.p = match self.pressure(&mesh) {
            Ok(p) => p,
            Err(e) => return Err(e),
        };
        s.nu = VolScalarField::uniform("nu", mesh, self.nu);
        Ok(s)
    }

    /// Run to `endTime`, calling `on_step` after each step with the step number
    /// (from 1) and the solver.
    ///
    /// # Errors
    /// As [`Self::solver`], or the first step that fails (a scheme or solver
    /// outside the ESI path's scope included).
    pub fn run_with(&self, mut on_step: impl FnMut(usize, &PimpleFoam)) -> Result<PimpleFoam, AppBuilderError> {
        let n = match self.n_steps() {
            Ok(n) => n,
            Err(e) => return Err(e),
        };
        let mut s = match self.solver() {
            Ok(s) => s,
            Err(e) => return Err(e),
        };
        for step in 1..=n {
            if let Err(e) = s.step() {
                return Err(e);
            }
            on_step(step, &s);
        }
        Ok(s)
    }

    /// Run to `endTime`.
    ///
    /// # Errors
    /// As [`Self::run_with`].
    pub fn run(&self) -> Result<PimpleFoam, AppBuilderError> {
        self.run_with(|_, _| {})
    }
}
