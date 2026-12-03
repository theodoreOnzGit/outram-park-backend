// SPDX-License-Identifier: AGPL-3.0-only
//! Turbomachinery models.
//!
//! - [`meanline_axial`]: the mean-line axial turbine ported from TurboFlow
//!   (gh:#2043). It sits beside
//!   `tampines_steam_tables::steam_turbine_equations::mean_flow_stages`
//!   (gh:#164), which it does not replace.

pub mod meanline_axial;
