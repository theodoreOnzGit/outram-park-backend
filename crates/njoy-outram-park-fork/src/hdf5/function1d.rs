// SPDX-License-Identifier: AGPL-3.0-only
//! OpenMC's scalar functions of energy (`openmc.data` `function.py`), as
//! plain data so a `no_std` build has them; [`super::nuclide_laws`] adds the
//! HDF5 writers.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
use crate::error::NjoyError;

/// A tabulated `(x, y)` function, written as OpenMC's `Tabulated1D`.
///
/// Ported from `function.py:378`. Note that `breakpoints` and `interpolation`
/// are **separate rank-1 attributes** here, not a vstack — so unlike the
/// tabulated laws this one is unaffected by the rank-2 limit in the module
/// docs.
#[derive(Debug, Clone, PartialEq)]
pub struct Tabulated1D {
    /// Abscissae.
    pub x: Vec<f64>,
    /// Ordinates.
    pub y: Vec<f64>,
    /// Interpolation-region breakpoints (1-based indices into `x`).
    pub breakpoints: Vec<i64>,
    /// ENDF interpolation code per region (2 = lin-lin).
    pub interpolation: Vec<i64>,
}

impl Tabulated1D {
    /// A single lin-lin region over the whole grid — the common case.
    pub fn lin_lin(x: Vec<f64>, y: Vec<f64>) -> Result<Self, NjoyError> {
        if x.len() != y.len() {
            return Err(NjoyError::Hdf5(format!(
                "a tabulated function needs matching x and y; got {} and {}",
                x.len(),
                y.len()
            )));
        }
        if x.len() < 2 {
            return Err(NjoyError::Hdf5(
                "a tabulated function needs at least two points".into(),
            ));
        }
        let n = x.len() as i64;
        Ok(Self {
            x,
            y,
            breakpoints: vec![n],
            interpolation: vec![2],
        })
    }

    /// A constant, as the two-point function OpenMC expects for a yield.
    pub fn constant(value: f64, e_min: f64, e_max: f64) -> Result<Self, NjoyError> {
        Self::lin_lin(vec![e_min, e_max], vec![value, value])
    }
}

/// A polynomial in the incident energy, written as OpenMC's `Polynomial`.
///
/// Ported from `function.py:475`. This is how ACE stores a polynomial ν̄
/// (`NU` block `LNU = 1`).
#[derive(Debug, Clone, PartialEq)]
pub struct Polynomial {
    /// Coefficients, lowest order first.
    pub coef: Vec<f64>,
}

/// Either representation OpenMC accepts for a scalar function of energy.
///
/// An enum rather than a trait object, per this workspace's Rust rules.
#[derive(Debug, Clone, PartialEq)]
pub enum Function1D {
    /// A tabulated function.
    Tabulated(Tabulated1D),
    /// A polynomial.
    Polynomial(Polynomial),
}
