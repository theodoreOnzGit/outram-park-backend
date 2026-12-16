// SPDX-License-Identifier: AGPL-3.0-only
//! The analysis half of `kovan-cli`'s commands, moved from `kovan::commands`
//! on 2026-12-15 (#2098). `kovan::commands` re-exports each module under its
//! old path and keeps the command-line glue.

pub mod call_graph;
pub mod code_walk;
pub mod derived_cache;
pub mod index;
pub mod index_control;
pub mod index_partition;
pub mod lsp_daemon;
pub mod mir_calls;
pub mod review_ivv;
pub mod scip_stack;
pub mod semq;
pub mod workspace;
