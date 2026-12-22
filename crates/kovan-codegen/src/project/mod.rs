//! Graphical codegen project rules (KOVAN codegen, gh:#2168).
//!
//! Each submodule is pure: it plans, renders or checks, and an adapter does
//! the filesystem, Cargo, LSP and Mindmap work. Stages are the ones in the
//! issue tracker: layout (#2170), indices (#2171), concept map (#2172),
//! drag-and-drop rules (#2173), Cargo (#2174), diagnostics (#2175) and
//! threading (#2176).

pub mod adapter;
pub mod block_ops;
pub mod canvas_edit;
pub mod canvas_flow;
pub mod canvas_model;
pub mod crates_io;
pub mod cargo_manifest;
pub mod concept_map;
pub mod diagnostics;
pub mod discovery;
pub mod drag_drop;
pub mod implementation_map;
pub mod indices;
pub mod layout;
pub mod manifest_edit;
pub mod methods;
pub mod new_item;
pub mod prelude;
pub mod prelude_fs;
pub mod prelude_plan;
pub mod prelude_view;
pub mod reaching;
pub mod session;
pub mod std_gate;
pub mod test_run;
pub mod threading;
pub mod threading_codegen;
