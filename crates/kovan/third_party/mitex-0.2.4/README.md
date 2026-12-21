# MiTeX 0.2.4 Typst scope (vendored, modified)

The Typst definitions that MiTeX's LaTeX-to-Typst output is evaluated
against (`mitex-scope`), used by kovan's "Write equation" live preview
(`src/app/equation_render.rs`, 2026-12-21).

- **Project:** MiTeX, <https://github.com/mitex-rs/mitex>
- **Authors:** Myriad-Dreamin, OrangeX4, Enter-tainer (MiTeX contributors)
- **Source:** `packages/mitex/specs/` at commit
  `f52d6c19ba` (the last commit before the 0.2.5 bump: the package that
  matches the `mitex` 0.2.4 crate on crates.io), fetched 2026-12-21
- **Licence:** Apache-2.0 (`LICENSE`, the package's own copy)

`mod.typ` and `prelude.typ` are unchanged. `specs/latex/standard.typ` is
**modified** for Typst 0.15, with a notice at its top:

1. The `@preview/xarrow:0.2.0` import is removed, and `arrow-handle`
   draws with Typst's built-in `stretch`, as MiTeX 0.2.8 does upstream.
   xarrow calls `style()`, which Typst removed, so every `\xrightarrow`-style
   command failed.
2. `angle.l` / `angle.r` are `chevron.l` / `chevron.r` (Typst renamed them),
   as in 0.2.8.
3. The KaTeX logo's `kai` (an unknown variable in Typst 0.15) is `K`, as in
   0.2.8.

Symbol names that MiTeX's Rust converter emits (`\partial` as `diff`, …)
are corrected in kovan's code, not here: see `RENAMES` in
`src/app/equation_render.rs`.
