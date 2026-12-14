// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! **Agentic** process-control code: everything developed or changed with AI
//! assistance since 2026-08-11 (`a9f71f01e`, the O(1) recurrences and the
//! Octave `z_domain` port onward).
//!
//! Maintainer direction, 2026-12-14 (gh:#2082): the crate keeps a **legacy**
//! copy (the pre-agentic v0.1.1 code, [`crate::legacy`], ground truth with
//! minimal agentic interference) and this **agentic** copy, which carries the
//! latest changes. Both are `pub(crate)`. The public API is unchanged: the
//! crate root re-exports `alpha_nightly`, `beta_testing` and `stable` from
//! here, so `chem_eng_real_time_process_control_simulator::alpha_nightly::…`
//! paths resolve exactly as before.
//!
//! PETIR is the workspace's maths crate. New maths for these controllers goes
//! there, and this module calls it; the PID controllers themselves stay in
//! this crate.
//!
//! Tier meaning (maintainer, 2026-12-14):
//! - [`alpha_nightly`]: **unverified and unvalidated**. Expect changes.
//! - [`beta_testing`]: **stabilised and validated**.
//! - [`stable`]: the stable API surface.

pub mod alpha_nightly;
pub mod beta_testing;
pub mod stable;
