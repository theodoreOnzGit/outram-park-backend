// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// PORTED from TurboFlow (https://github.com/turbo-sim/TurboFlow), commit
// cd4b28b (2026-11-05), the axial-turbine performance analysis
// (`turboflow/axial_turbine/`).
//
//   MIT License
//
//   Copyright (c) 2024 Lasse Borg Anderson, Roberto Agromayor, Fredrik
//   Haglind, Lars Nord
//
//   Permission is hereby granted, free of charge, to any person obtaining a
//   copy of this software and associated documentation files (the
//   "Software"), to deal in the Software without restriction, including
//   without limitation the rights to use, copy, modify, merge, publish,
//   distribute, sublicense, and/or sell copies of the Software, and to permit
//   persons to whom the Software is furnished to do so, subject to the
//   following conditions:
//
//   The above copyright notice and this permission notice shall be included
//   in all copies or substantial portions of the Software.
//
//   THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//   OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//   MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
//   NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
//   DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
//   OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
//   USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// This port is distributed under AGPL-3.0-only, as part of OUTRAM PARK.

//! Mean-line axial turbine, ported from **TurboFlow** (epic gh:#2043).
//!
//! > Research, education and V&V only. AI-written port, not reviewed by a
//! > human. Not for turbine design, plant operation or any safety decision.
//!
//! TurboFlow (Anderson, Agromayor, Haglind and Nord, DTU; method paper
//! Anderson et al. 2024, *J. Turbomach.* 147, 041002,
//! doi:10.1115/1.4066741) models an axial turbine as a series of cascades,
//! each evaluated at its mean radius: velocity triangles at inlet, throat and
//! exit, empirical loss and deviation correlations from the blade geometry,
//! and a choking criterion. The cascade exit states are unknowns of one
//! nonlinear system.
//!
//! # Relation to `mean_flow_stages`
//!
//! This sits **beside**
//! `tampines_steam_tables::steam_turbine_equations::mean_flow_stages`
//! (gh:#164) and does not replace it (decision recorded on gh:#2043). That
//! model closes each stage with hand-set lift and drag coefficients. This one
//! derives loss and exit angle from the blade geometry (gh:#165), and carries
//! a flow area per cascade from the hub and tip radii (gh:#166).
//!
//! # Verification
//!
//! Every function is compared with TurboFlow itself, run unmodified at
//! `cd4b28b` by `dev/turboflow_reference/generate.py`, against the gates
//! fixed in `verification_and_validation/turboflow_meanline/PLAN.md` before
//! the port was written.
//!
//! # Conventions kept from upstream
//!
//! Angles are in **degrees**, as TurboFlow keeps them; lengths in metres.
//! Public constructors take `uom` quantities; the evaluated geometry carries
//! plain `f64` in those units, as upstream's arrays do, so a reviewer can
//! read it against the Python line by line.

pub mod cascade;
pub mod choking;
pub mod deviation;
pub mod fluid;
pub mod geometry;
pub mod losses;
pub mod turbine;

#[cfg(test)]
mod reference_loader;
#[cfg(test)]
mod turbine_tests;
#[cfg(test)]
mod validation_tests;

pub use cascade::{BlockageModel, Plane};
pub use choking::ChokingCriterion;
pub use deviation::DeviationModel;
pub use fluid::{FluidProperties, TurboFluid};
pub use geometry::{CascadeGeometry, CascadeGeometryInput, CascadeType, TurbineGeometry};
pub use losses::{LossCoefficient, LossModel, LossOptions};
pub use turbine::{MeanlineProblem, MeanlineSolution, ModelOptions, OperatingPoint, TurbineEvaluation};
