#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
pub mod second_order_transfer_fn;
pub mod first_order_transfer_fn;
pub mod decaying_sinusoid;
pub mod first_order_transfer_fn_with_zeroes;
pub mod decaying_exponentials;

/// The controller-level step-cost regression test (bead `op-fm5`). The
/// recurrence tests themselves moved to PETIR with the blocks (gh:#2082).
#[cfg(test)]
mod recurrence_tests;

use crate::alpha_nightly::errors::ChemEngProcessControlSimulatorError;
use petir::transfer_fn::ZDomainError;

/// Map a PETIR transfer-function error onto this tier's error type.
///
/// The blocks only ever return `UnstableDampingFactorForStableTransferFunction`,
/// which maps to the variant of the same name; anything else PETIR may add
/// later (its enum is `#[non_exhaustive]`) becomes a `GenericStringError`
/// carrying PETIR's message, so this crate's error enum does not change.
pub(crate) fn from_petir(error: ZDomainError) -> ChemEngProcessControlSimulatorError {
    match error {
        ZDomainError::UnstableDampingFactorForStableTransferFunction => {
            ChemEngProcessControlSimulatorError::UnstableDampingFactorForStableTransferFunction
        }
        other => ChemEngProcessControlSimulatorError::GenericStringError(format!("{other}")),
    }
}
