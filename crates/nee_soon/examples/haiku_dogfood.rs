// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 OUTRAM PARK contributors
//
// This file is part of OUTRAM PARK.
//
// OUTRAM PARK is free software: you can redistribute it and/or modify it
// under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, version 3 of the License only.
//
// OUTRAM PARK is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License along
// with OUTRAM PARK.  If not, see <https://www.gnu.org/licenses/>.

//! # The Haiku dogfood result, compiled
//!
//! The workspace's API rule is *"if it is too complex for Haiku, it is a bad
//! API"*, and it is a test, not a slogan: a small model has no budget to read
//! the source, so it can only use what the interface itself makes
//! discoverable.
//!
//! The `main` below is **the program a Haiku agent wrote on 2026-09-19** given
//! the rendered [`nee_soon::coupling`] and [`nee_soon::mgxs`] API reference and
//! nothing else — no repository access, no source, no examples. It is kept here
//! compiled so the claim "this API is usable from the docs alone" is checked by
//! the build rather than asserted.
//!
//! ## Result: one round trip, zero exceptions
//!
//! Everything resolved first time: the four-argument constructor, the chained
//! `with_*` setters returning `Self`, `GroupStructure::two_group` as the way to
//! get a two-group split, `MgxsRun`'s three public fields, and passing
//! `&run.library` (not `&run`) to `solve_infinite_medium`.
//!
//! That last one is the informative pass. The natural wrong guess is
//! `solve_infinite_medium(&run)`, because `run` is what the previous call
//! returned; the field documentation naming `library` as the group constants is
//! what made the right call findable. Compare the ten wrong guesses the
//! workspace `CLAUDE.md` records from an Opus session against the Python wheel
//! **with** full source access.
//!
//! The helper functions it was told to assume exist are supplied here so the
//! file builds; only `main` is the agent's.

use nee_soon::coupling::McToGenFoam;
use nee_soon::mgxs::GroupStructure;
use outram_mc_libs::geometry::geometry::Geometry;
use outram_mc_libs::geometry::position::Position;
use outram_mc_libs::outrammc as openmc;
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::transport_csg::SourceBox;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

const HALF: f64 = 10.0;

// ── The agent's program, verbatim in shape ───────────────────────────────────

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let coupling = McToGenFoam::new(geometry(), materials(), nuclides(), source())
        .with_groups(GroupStructure::two_group(50000.0)?)
        .with_particles(800);

    let run = coupling.generate_mgxs()?;
    println!("Monte Carlo k_eff = {:.6} +/- {:.6}", run.k_eff, run.k_std);

    let k_inf = coupling.solve_infinite_medium(&run.library)?;
    println!("GeN-Foam k_inf    = {k_inf:.6}");

    let diff_pcm = (k_inf - run.k_eff) / run.k_eff * 1.0e5;
    println!("difference        = {diff_pcm:+.1} pcm");

    Ok(())
}

// ── Helpers the agent was told to assume ─────────────────────────────────────

/// A reflective cube of HEU, written with `outrammc` and lowered. The
/// materials' nuclides come in the order of [`nuclides`].
fn model() -> openmc::Lowered {
    let room = ThermodynamicTemperature::new::<kelvin>(293.6);
    let metal = openmc::Material::new("HEU")
        .add_nuclide("U234", 4.9184e-4)
        .add_nuclide("U235", 4.4994e-2)
        .add_nuclide("U238", 2.4984e-3)
        .temperature(room);
    let [left, right] = [-HALF, HALF].map(|x| openmc::XPlane(openmc::cm_exact(x)).reflective());
    let [front, back] = [-HALF, HALF].map(|y| openmc::YPlane(openmc::cm_exact(y)).reflective());
    let [bottom, top] = [-HALF, HALF].map(|z| openmc::ZPlane(openmc::cm_exact(z)).reflective());
    let inside = !&left & -&right & !&front & -&back & !&bottom & -&top;
    openmc::Geometry::new(vec![openmc::Cell::new(&metal, inside)]).lower()
}

fn geometry() -> Geometry {
    model().geometry
}

fn materials() -> Vec<Material> {
    model().materials
}

fn nuclides() -> Vec<Nuclide> {
    vec![
        Nuclide::from_core("U234").expect("U234 in CORE WMP library"),
        Nuclide::from_core("U235").expect("U235 in CORE WMP library"),
        Nuclide::from_core("U238").expect("U238 in CORE WMP library"),
    ]
}

fn source() -> SourceBox {
    SourceBox {
        lower: Position::new(-HALF, -HALF, -HALF),
        upper: Position::new(HALF, HALF, HALF),
    }
}
