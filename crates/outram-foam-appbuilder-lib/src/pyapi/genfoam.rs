// SPDX-License-Identifier: AGPL-3.0-only

//! **A GeN-Foam neutron-diffusion case stated in Rust** (gh:#2260).
//!
//! [`GeNFoamDiffusionModel`] holds what [`super::PimpleFoamModel`] holds for
//! CFD: the mesh, the cross sections ([`NuclearDataInput`]), the flux boundary
//! conditions, the pseudo-time controls and the linear solver. It exports a
//! case GeN-Foam `652b3da` runs, reads it back, or runs in memory.
//!
//! Supported: one region (`neutroRegion`) with `diffusionNeutronics`,
//! `eigenvalueNeutronics true`, flux `zeroGradient` or `fixedValue`, starting
//! from flux 1 and `keff` 1, `Gauss linear uncorrected`, PCG/DIC with
//! `relTol` 0. **Anything else is refused**: on import, every file must say
//! exactly what the model would write.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use core::fmt::Write as _;

use outram_foam_basic_lib::fields::boundary::bc::BoundaryCondition;
use outram_foam_basic_lib::ldu_matrix::SolverSettings;

use super::{unsupported, BlockMesh, HexBlock, Patch, PatchType};
use crate::error::AppBuilderError;
use crate::genfoam::neutronics::diffusion::{DiffusionNeutronics, DiffusionSettings};
use crate::genfoam::neutronics::pseudo_time::{run_pseudo_time_eigenvalue, PseudoTimeControls, PseudoTimeRecord};
use crate::genfoam::neutronics::xs::input::{NuclearDataInput, StateInput, ZoneConstantsInput, ZoneStateInput};
use crate::genfoam::neutronics::xs::CrossSectionData;
use crate::io::nuclear_data::write_nuclear_data;

/// A scalar-flux boundary condition.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FluxBc {
    /// `zeroGradient`.
    ZeroGradient,
    /// `fixedValue`.
    FixedValue(f64),
}

/// An eigenvalue neutron-diffusion case. See the module documentation.
#[derive(Debug, Clone)]
pub struct GeNFoamDiffusionModel {
    /// `system/neutroRegion/blockMeshDict`; block zones name the
    /// cross-section zones.
    pub mesh: BlockMesh,
    /// `constant/neutroRegion/nuclearData`.
    pub nuclear_data: NuclearDataInput,
    /// Patch name and flux condition (`0/neutroRegion/defaultFlux`).
    pub flux_boundary: Vec<(String, FluxBc)>,
    /// `controlDict` time controls and `pTarget`.
    pub controls: PseudoTimeControls,
    /// `fvSolution`: PCG/DIC tolerance and iteration limit.
    pub linear: SolverSettings,
}

/// What a run produced.
#[derive(Debug, Clone)]
pub struct GeNFoamResult {
    /// One record per pseudo-time step.
    pub history: Vec<PseudoTimeRecord>,
    /// Final flux per group and cell.
    pub flux: Vec<Vec<f64>>,
}

const HEADER: &str = "FoamFile\n{\n    version     2.0;\n    format      ascii;\n";

fn header(class: &str, object: &str) -> String {
    format!("{HEADER}    class       {class};\n    object      {object};\n}}\n\n")
}

fn run_error(what: &'static str, detail: String) -> AppBuilderError {
    AppBuilderError::Parse { file: String::from(what), line: 0, msg: detail }
}

impl GeNFoamDiffusionModel {
    /// GeN-Foam's guided slab 1: a 1.5 m reactor slab of 151 cells, one energy
    /// group, six precursor families, zero flux at top and bottom, run to
    /// `endTime` 60 with every solver at 1e-14. Cross sections as the tutorial
    /// states them (per metre).
    #[must_use]
    pub fn reactor_slab_1d() -> Self {
        let mesh = BlockMesh {
            scale: 1.0,
            vertices: vec![
                [0.0, 0.0, 0.0],
                [0.1, 0.0, 0.0],
                [0.1, 0.1, 0.0],
                [0.0, 0.1, 0.0],
                [0.0, 0.0, 1.5],
                [0.1, 0.0, 1.5],
                [0.1, 0.1, 1.5],
                [0.0, 0.1, 1.5],
            ],
            blocks: vec![HexBlock {
                vertices: [0, 1, 2, 3, 4, 5, 6, 7],
                cells: [1, 1, 151],
                grading: [1.0; 3],
                zone: Some(String::from("zone0")),
            }],
            patches: vec![
                Patch {
                    name: String::from("walls"),
                    patch_type: PatchType::Patch,
                    faces: vec![[0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]],
                },
                Patch { name: String::from("bottom"), patch_type: PatchType::Patch, faces: vec![[0, 3, 2, 1]] },
                Patch { name: String::from("top"), patch_type: PatchType::Patch, faces: vec![[4, 5, 6, 7]] },
            ],
        };
        let zone = ZoneStateInput {
            name: String::from("zone0"),
            d: vec![0.1275],
            nu_sigma_eff: vec![5.5675],
            sigma_pow: vec![1.0],
            sigma_removal: vec![5.0082],
            chi_prompt: vec![1.0],
            chi_delayed: vec![1.0],
            scattering: vec![vec![vec![0.1]]],
            constants: Some(ZoneConstantsInput {
                fuel_fraction: 0.4,
                iv: vec![7.1e-8],
                disc_factor: vec![1.0],
                integral_flux: vec![1.0],
                beta: vec![7.2315e-05, 0.000609661, 0.000471181, 0.00118907, 0.000445487, 9.58515e-05],
                lambda: vec![0.0125371, 0.0300828, 0.109879, 0.325484, 1.3036, 9.51817],
                ..ZoneConstantsInput::default()
            }),
        };
        let nuclear_data = NuclearDataInput {
            energy_groups: 1,
            prec_groups: 6,
            legendre_moments: 1,
            poly_spline_mode: 1,
            fast_neutrons: true,
            xs_variables: Vec::new(),
            do_not_parametrize: Vec::new(),
            states: vec![StateInput { name: String::from("reference"), parameters: Default::default(), zones: vec![zone] }],
        };
        Self {
            mesh,
            nuclear_data,
            flux_boundary: vec![
                (String::from("walls"), FluxBc::ZeroGradient),
                (String::from("bottom"), FluxBc::FixedValue(0.0)),
                (String::from("top"), FluxBc::FixedValue(0.0)),
            ],
            controls: PseudoTimeControls::guided(1e-9, 60.0, 1.0, 1.0, 0.01, 1e6),
            linear: SolverSettings { tolerance: 1e-14, max_iter: 1000 },
        }
    }

    /// The case as `(path under the case directory, file text)`.
    ///
    /// # Errors
    /// Controls outside the supported set.
    pub fn case_files(&self) -> Result<Vec<(&'static str, String)>, AppBuilderError> {
        let c = &self.controls;
        let Some(write_interval) = c.write_interval else {
            return Err(unsupported("a writeControl other than adjustableRunTime"));
        };
        if !c.adjust_time_step || c.min_delta_t != crate::genfoam::neutronics::pseudo_time::VSMALL {
            return Err(unsupported("adjustTimeStep off, or a minDeltaT"));
        }
        let control = format!(
            "{}application     GeN-Foam;\nstartFrom       startTime;\nstartTime       0;\nstopAt          endTime;\nendTime         {:?};\ndeltaT          {:?};\nwriteControl    adjustableRunTime;\nwriteInterval   {:?};\npurgeWrite      0;\nwriteFormat     ascii;\nwritePrecision  17;\nwriteCompression off;\ntimeFormat      general;\ntimePrecision   8;\nrunTimeModifiable true;\n\nregionSolvers\n{{\n    neutroRegion    diffusionNeutronics;\n}}\n\nremoveBaffles\n{{\n    neutroRegion    false;\n}}\n\nadjustTimeStep  true;\nmaxDeltaT       {:?};\nmaxCo           5;\nmaxPowerVariation {:?};\n",
            header("dictionary", "controlDict"),
            c.end_time,
            c.delta_t,
            write_interval,
            c.max_delta_t,
            c.max_power_variation,
        );
        let schemes = format!(
            "{}ddtSchemes\n{{\n    default         Euler;\n}}\n\ngradSchemes\n{{\n    default         Gauss linear;\n}}\n\ndivSchemes\n{{\n    default         Gauss linear;\n}}\n\nlaplacianSchemes\n{{\n    default         Gauss linear uncorrected;\n}}\n\ninterpolationSchemes\n{{\n    default         linear;\n}}\n\nsnGradSchemes\n{{\n    default         uncorrected;\n}}\n",
            header("dictionary", "fvSchemes"),
        );
        let solver = |key: &str, kind: &str, precon: &str| {
            format!(
                "    \"{key}\"\n    {{\n        solver          {kind};\n        preconditioner  {precon};\n        tolerance       {:?};\n        relTol          0;\n        maxIter         {};\n    }}\n",
                self.linear.tolerance, self.linear.max_iter
            )
        };
        let solution = format!(
            "{}solvers\n{{\n{}{}}}\n\nneutronTransport\n{{\n}}\n",
            header("dictionary", "fvSolution"),
            solver("prec.*", "PBiCG", "DILU"),
            solver("flux.*", "PCG", "DIC"),
        );
        let mut flux = header("volScalarField", "defaultFlux");
        flux.push_str("dimensions      [0 -2 -1 0 0 0 0];\n\ninternalField   uniform 1;\n\nboundaryField\n{\n");
        for (name, bc) in &self.flux_boundary {
            let body = match bc {
                FluxBc::ZeroGradient => String::from("type zeroGradient;"),
                FluxBc::FixedValue(v) => format!("type fixedValue;\n        value uniform {v:?};"),
            };
            let _ = write!(flux, "    {name}\n    {{\n        {body}\n    }}\n");
        }
        flux.push_str("}\n");
        let mesh = super::PimpleFoamModel::block_mesh_text_of(&self.mesh);
        Ok(vec![
            ("system/controlDict", control),
            ("system/neutroRegion/blockMeshDict", mesh),
            ("system/neutroRegion/fvSchemes", schemes),
            ("system/neutroRegion/fvSolution", solution),
            ("constant/multiRegionCouplingDict", format!("{}mappings\n{{\n    neutroRegion\n    {{\n    }}\n}}\n", header("dictionary", "multiRegionCouplingDict"))),
            ("constant/neutroRegion/neutronicsProperties", format!("{}eigenvalueNeutronics true;\n", header("dictionary", "neutronicsProperties"))),
            ("constant/neutroRegion/nuclearData", write_nuclear_data(&self.nuclear_data, "Written by outram-foam-appbuilder-lib pyapi")),
            ("0/uniform/reactorState", format!("{}keff            1;\npTarget         {:?};\n", header("dictionary", "reactorState"), c.p_target)),
            ("0/neutroRegion/defaultFlux", flux),
        ])
    }

    #[cfg(feature = "std")]
    /// Write the case into `dir`.
    ///
    /// # Errors
    /// As [`Self::case_files`], or if a file cannot be written.
    pub fn export_to_case(&self, dir: impl AsRef<std::path::Path>) -> Result<(), AppBuilderError> {
        match self.case_files() {
            Ok(files) => super::export::write_files(dir.as_ref(), files),
            Err(e) => Err(e),
        }
    }

    /// Run to `endTime` in memory.
    ///
    /// # Errors
    /// A mesh, zone, patch or cross section the solver rejects.
    pub fn run(&self) -> Result<GeNFoamResult, AppBuilderError> {
        let (mesh, cell_zones) = match super::run::fv_mesh_of(&self.mesh) {
            Ok(m) => m,
            Err(e) => return Err(e),
        };
        let xs = match CrossSectionData::from_input(&self.nuclear_data) {
            Ok(x) => x,
            Err(e) => return Err(run_error("nuclearData", e.to_string())),
        };
        let mut zone_of_cell = vec![usize::MAX; mesh.n_cells];
        for (name, cells) in &cell_zones {
            let Some(zone) = (0..xs.zone_count()).find(|&i| matches!(xs.zone(i), Some(z) if z.name() == name)) else {
                return Err(unsupported("a block zone with no cross sections"));
            };
            for &c in cells {
                zone_of_cell[c] = zone;
            }
        }
        if zone_of_cell.contains(&usize::MAX) {
            return Err(unsupported("a cell outside every block zone"));
        }
        let mut boundary = Vec::with_capacity(mesh.patches.len());
        for patch in &mesh.patches {
            let Some((_, bc)) = self.flux_boundary.iter().find(|(n, _)| *n == patch.name) else {
                return Err(unsupported("a mesh patch with no flux condition"));
            };
            boundary.push(match bc {
                FluxBc::ZeroGradient => BoundaryCondition::ZeroGradient,
                FluxBc::FixedValue(v) => BoundaryCondition::FixedValue(*v),
            });
        }
        let settings = DiffusionSettings { linear: self.linear, ..DiffusionSettings::default() };
        let mut solver = match DiffusionNeutronics::new(mesh, &xs, &zone_of_cell, &[], &boundary, settings) {
            Ok(s) => s,
            Err(e) => return Err(run_error("diffusionNeutronics", e.to_string())),
        };
        let history = match run_pseudo_time_eigenvalue(&mut solver, &self.controls) {
            Ok(h) => h,
            Err(e) => return Err(run_error("pseudo-time loop", e.to_string())),
        };
        let flux = solver.state().flux().iter().map(|f| f.internal.as_slice().to_vec()).collect();
        Ok(GeNFoamResult { history, flux })
    }
}
