// SPDX-License-Identifier: AGPL-3.0-only

//! [`PimpleFoamModel`] as the text of an OpenFOAM case (gh:#2262). Numbers are
//! written in Rust's shortest form that reads back to the same bits.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use core::fmt::Write as _;

use super::{unsupported, PatchType, PimpleFoamModel, PressureBc, VelocityBc};
use crate::error::AppBuilderError;
use crate::io::control_dict::{StartControl, StopControl, WriteControl, WriteFormat};
use crate::io::fv_schemes::{DdtScheme, DivScheme, GradScheme, InterpolationScheme, LaplacianScheme, SnGradScheme};
use crate::io::fv_solution::LinearSolverType;

#[cfg(feature = "std")]
/// Write `files` under `dir`, creating directories as needed.
pub(super) fn write_files(dir: &std::path::Path, files: Vec<(&'static str, String)>) -> Result<(), AppBuilderError> {
    for (rel, text) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            if let Err(source) = std::fs::create_dir_all(parent) {
                return Err(AppBuilderError::Io { path: parent.to_path_buf(), source });
            }
        }
        if let Err(source) = std::fs::write(&path, text) {
            return Err(AppBuilderError::Io { path, source });
        }
    }
    Ok(())
}

fn header(class: &str, location: &str, object: &str) -> String {
    format!(
        "FoamFile\n{{\n    version     2.0;\n    format      ascii;\n    class       {class};\n    location    \"{location}\";\n    object      {object};\n}}\n\n"
    )
}

fn v3(v: [f64; 3]) -> String {
    format!("({:?} {:?} {:?})", v[0], v[1], v[2])
}

fn grad_word(g: &GradScheme) -> Result<String, AppBuilderError> {
    match g {
        GradScheme::GaussLinear => Ok(String::from("Gauss linear")),
        GradScheme::CellLimitedGaussLinear(k) => Ok(format!("cellLimited Gauss linear {k:?}")),
        _ => Err(unsupported("a gradient scheme other than Gauss linear or cellLimited Gauss linear")),
    }
}

impl PimpleFoamModel {
    /// The case as `(path under the case directory, file text)`.
    ///
    /// # Errors
    /// [`AppBuilderError::UnsupportedScheme`] for anything the writer does not
    /// write.
    pub fn case_files(&self) -> Result<Vec<(&'static str, String)>, AppBuilderError> {
        let control = self.control_dict_text()?;
        let schemes = self.fv_schemes_text()?;
        let solution = self.fv_solution_text()?;
        let transport = format!(
            "{}transportModel  Newtonian;\n\nnu              {:?};\n",
            header("dictionary", "constant", "transportProperties"),
            self.nu
        );
        let turbulence = format!(
            "{}simulationType  laminar;\n",
            header("dictionary", "constant", "turbulenceProperties")
        );
        Ok(vec![
            ("system/controlDict", control),
            ("system/blockMeshDict", Self::block_mesh_text_of(&self.mesh)),
            ("system/fvSchemes", schemes),
            ("system/fvSolution", solution),
            ("constant/transportProperties", transport),
            ("constant/turbulenceProperties", turbulence),
            ("0/U", self.velocity_text()),
            ("0/p", self.pressure_text()),
        ])
    }

    #[cfg(feature = "std")]
    /// Write the case into `dir`, creating directories as needed. Every file is
    /// built before the first is written.
    ///
    /// # Errors
    /// As [`Self::case_files`], or if a file cannot be written.
    pub fn export_to_case(&self, dir: impl AsRef<std::path::Path>) -> Result<(), AppBuilderError> {
        match self.case_files() {
            Ok(files) => write_files(dir.as_ref(), files),
            Err(e) => Err(e),
        }
    }

    pub(super) fn block_mesh_text_of(m: &super::BlockMesh) -> String {
        let mut s = header("dictionary", "system", "blockMeshDict");
        let _ = write!(s, "scale {:?};\n\nvertices\n(\n", m.scale);
        for v in &m.vertices {
            let _ = writeln!(s, "    {}", v3(*v));
        }
        s.push_str(");\n\nblocks\n(\n");
        for b in &m.blocks {
            let v = b.vertices;
            let c = b.cells;
            let _ = writeln!(
                s,
                "    hex ({} {} {} {} {} {} {} {}) {}({} {} {}) simpleGrading {}",
                v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7],
                b.zone.as_ref().map(|z| format!("{z} ")).unwrap_or_default(),
                c[0], c[1], c[2], v3(b.grading)
            );
        }
        s.push_str(");\n\nboundary\n(\n");
        for p in &m.patches {
            let kind = match p.patch_type {
                PatchType::Wall => "wall",
                PatchType::Patch => "patch",
                PatchType::Empty => "empty",
            };
            let _ = write!(s, "    {}\n    {{\n        type {kind};\n        faces\n        (\n", p.name);
            for f in &p.faces {
                let _ = writeln!(s, "            ({} {} {} {})", f[0], f[1], f[2], f[3]);
            }
            s.push_str("        );\n    }\n");
        }
        s.push_str(");\n");
        s
    }

    fn velocity_text(&self) -> String {
        let mut s = header("volVectorField", "0", "U");
        let _ = write!(
            s,
            "dimensions      [0 1 -1 0 0 0 0];\n\ninternalField   uniform {};\n\nboundaryField\n{{\n",
            v3(self.u.internal)
        );
        for (name, bc) in &self.u.boundary {
            let body = match bc {
                VelocityBc::FixedValue(v) => format!("type fixedValue;\n        value uniform {};", v3(*v)),
                VelocityBc::NoSlip => String::from("type noSlip;"),
                VelocityBc::ZeroGradient => String::from("type zeroGradient;"),
                VelocityBc::Empty => String::from("type empty;"),
            };
            let _ = write!(s, "    {name}\n    {{\n        {body}\n    }}\n");
        }
        s.push_str("}\n");
        s
    }

    fn pressure_text(&self) -> String {
        let mut s = header("volScalarField", "0", "p");
        let _ = write!(
            s,
            "dimensions      [0 2 -2 0 0 0 0];\n\ninternalField   uniform {:?};\n\nboundaryField\n{{\n",
            self.p.internal
        );
        for (name, bc) in &self.p.boundary {
            let body = match bc {
                PressureBc::FixedValue(v) => format!("type fixedValue;\n        value uniform {v:?};"),
                PressureBc::ZeroGradient => String::from("type zeroGradient;"),
                PressureBc::Empty => String::from("type empty;"),
            };
            let _ = write!(s, "    {name}\n    {{\n        {body}\n    }}\n");
        }
        s.push_str("}\n");
        s
    }

    fn control_dict_text(&self) -> Result<String, AppBuilderError> {
        let c = &self.control;
        let (StartControl::StartTime(start), StopControl::EndTime(end)) = (&c.start, &c.stop) else {
            return Err(unsupported("startFrom other than startTime, or stopAt other than endTime"));
        };
        let WriteControl::TimeStep(every) = c.write_control else {
            return Err(unsupported("writeControl other than timeStep"));
        };
        if c.write_format != WriteFormat::Ascii || c.adjust_time_step {
            return Err(unsupported("binary output or adjustTimeStep"));
        }
        let mut s = header("dictionary", "system", "controlDict");
        let _ = write!(
            s,
            "application     pimpleFoam;\nstartFrom       startTime;\nstartTime       {start:?};\nstopAt          endTime;\nendTime         {end:?};\ndeltaT          {:?};\nwriteControl    timeStep;\nwriteInterval   {every};\npurgeWrite      {};\nwriteFormat     ascii;\nwritePrecision  {};\nwriteCompression off;\ntimeFormat      general;\ntimePrecision   6;\nrunTimeModifiable {};\n",
            c.delta_t,
            c.purge_write,
            c.write_precision,
            c.run_time_modifiable,
        );
        Ok(s)
    }

    fn fv_schemes_text(&self) -> Result<String, AppBuilderError> {
        let f = &self.schemes;
        let ddt = match f.ddt {
            DdtScheme::Euler => "Euler",
            DdtScheme::Backward => "backward",
            _ => return Err(unsupported("ddt other than Euler or backward")),
        };
        let grad = match grad_word(&f.default_grad) {
            Ok(g) => g,
            Err(e) => return Err(e),
        };
        let grad_u = match &f.grad_u {
            None => String::new(),
            Some(g) => match grad_word(g) {
                Ok(g) => format!("    grad(U)         {g};\n"),
                Err(e) => return Err(e),
            },
        };
        let div = match &f.default_div {
            DivScheme::GaussLinear => "Gauss linear",
            DivScheme::GaussUpwind => "Gauss upwind",
            DivScheme::GaussLinearUpwind(_) => "Gauss linearUpwind grad(U)",
            _ => return Err(unsupported("div(phi,U) other than Gauss linear, upwind or linearUpwind")),
        };
        let sn = match f.default_sn_grad {
            SnGradScheme::Corrected => String::from("corrected"),
            SnGradScheme::Uncorrected => String::from("uncorrected"),
            SnGradScheme::Limited(k) => format!("limited {k:?}"),
        };
        let (laplacian, wants) = match f.default_laplacian {
            LaplacianScheme::GaussLinearOrthogonal => (String::from("orthogonal"), SnGradScheme::Uncorrected),
            LaplacianScheme::GaussLinearUncorrected => (String::from("uncorrected"), SnGradScheme::Uncorrected),
            LaplacianScheme::GaussLinearCorrected => (String::from("corrected"), SnGradScheme::Corrected),
            LaplacianScheme::GaussLinearLimited(k) => (format!("limited {k:?}"), SnGradScheme::Limited(k)),
        };
        // the ESI step takes the laplacian's snGrad for both
        if f.default_sn_grad != wants {
            return Err(unsupported("snGrad scheme differing from the laplacian's"));
        }
        if !matches!(f.default_interpolation, InterpolationScheme::Linear) {
            return Err(unsupported("interpolation other than linear"));
        }
        let mut s = header("dictionary", "system", "fvSchemes");
        let _ = write!(
            s,
            "ddtSchemes\n{{\n    default         {ddt};\n}}\n\ngradSchemes\n{{\n    default         {grad};\n{grad_u}}}\n\ndivSchemes\n{{\n    default         none;\n    div(phi,U)      {div};\n    div((nuEff*dev2(T(grad(U))))) Gauss linear;\n}}\n\nlaplacianSchemes\n{{\n    default         Gauss linear {laplacian};\n}}\n\ninterpolationSchemes\n{{\n    default         linear;\n}}\n\nsnGradSchemes\n{{\n    default         {sn};\n}}\n"
        );
        Ok(s)
    }

    fn fv_solution_text(&self) -> Result<String, AppBuilderError> {
        let f = &self.solution;
        if !f.relaxation_fields.is_empty() || !f.relaxation_equations.is_empty() {
            return Err(unsupported("relaxationFactors"));
        }
        if f.pimple.consistent || f.pimple.correct_phi || f.pimple.frozen_flow {
            return Err(unsupported("PIMPLE consistent, correctPhi or frozenFlow"));
        }
        let mut keys: Vec<&String> = f.solvers.keys().collect();
        keys.sort();
        let mut s = header("dictionary", "system", "fvSolution");
        s.push_str("solvers\n{\n");
        for key in keys {
            let Some(c) = f.solvers.get(key) else { continue };
            let kind = match (&c.solver, c.preconditioner.as_deref(), c.smoother.as_deref()) {
                (LinearSolverType::Pcg, Some("DIC"), None) => "solver          PCG;\n        preconditioner  DIC;",
                (LinearSolverType::Gamg, _, Some("GaussSeidel")) => "solver          GAMG;\n        smoother        GaussSeidel;",
                (LinearSolverType::SmoothSolver, _, Some("symGaussSeidel")) => {
                    "solver          smoothSolver;\n        smoother        symGaussSeidel;"
                }
                _ => return Err(unsupported("a linear solver other than PCG/DIC, GAMG/GaussSeidel or smoothSolver/symGaussSeidel")),
            };
            if c.n_sweep != 1 {
                return Err(unsupported("nSweeps other than 1"));
            }
            let _ = write!(
                s,
                "    {key}\n    {{\n        {kind}\n        tolerance       {:?};\n        relTol          {:?};\n        maxIter         {};\n    }}\n",
                c.tolerance, c.rel_tol, c.max_iter
            );
        }
        let p = &f.pimple;
        let _ = write!(
            s,
            "}}\n\nPIMPLE\n{{\n    momentumPredictor         yes;\n    nOuterCorrectors          {};\n    nCorrectors               {};\n    nNonOrthogonalCorrectors  {};\n    pRefCell                  0;\n    pRefValue                 0;\n}}\n",
            p.n_outer_correctors, p.n_correctors, p.n_non_orthogonal_correctors
        );
        Ok(s)
    }
}
