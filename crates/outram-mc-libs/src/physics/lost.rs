// SPDX-License-Identifier: AGPL-3.0-only
//! What OpenMC writes to a particle restart file for a lost particle
//! (`Particle::write_restart`, `src/particle.cpp`, v0.16.0, MIT): the batch,
//! generation and particle id, and the **source** site the history started
//! from, so it can be run again.

use crate::geometry::position::{Direction, Position};

/// One lost history, as `openmc.Particle` reads it back.
#[derive(Debug, Clone, Copy)]
pub struct LostParticle {
    /// The batch it was lost in, from 1.
    pub batch: usize,
    /// The generation within the batch, from 1.
    pub generation: usize,
    /// OpenMC's particle id.
    pub id: u64,
    /// The source site's position \[cm\].
    pub r: Position,
    /// The source site's direction.
    pub u: Direction,
    /// The source site's energy \[eV\].
    pub e: f64,
    /// The source site's weight.
    pub wgt: f64,
    /// The source site's time \[s\].
    pub time: f64,
}
