// SPDX-License-Identifier: AGPL-3.0-only
//! **NJOY2016 numerics that live in PETIR** (maintainer, 2026-12-18: "njoy
//! math can live as njoy mod in petir").
//!
//! Translations of NJOY's maths routines, kept bit-identical to their
//! upstream so `njoy-outram-park-fork` stays code-to-code identical with
//! NJOY2016 while the maths has one home. NJOY's physics stays in that crate.
//!
//! | NJOY2016 | PETIR |
//! |---|---|
//! | `mathm.f90` `erfc` (SLATEC `derfc`), `csevl`, `initds`, `legndr` | [`mathm`] (`legndr` is `legndr_kinematics`) |
//! | GROUPR matrix's textbook Legendre recursion (this port's, not upstream's) | [`mathm::legndr_groupr_matrix`] |

pub mod mathm;
