# Geometry before and after the `outrammc` API refactor (2026-12-23)

**Methodology.** The same three drawing examples were run on the code before
the refactor (`f150fc4fd`) and on the refactored branch, each in its own target
directory. Every pixel is a `Geometry::locate` on the assembled geometry. The
images were compared byte for byte.

- `cargo run --release -p nee_soon --example htr10_geometry_images`
- `cargo run --release -p nee_soon --example htr10_random_triso_images`
- `cargo run --release -p outram-mc-libs --example region_bed_images -- <dir>`

**Result.** All 27 images are byte-identical between `before/` and `after/`.
This covers only the geometries drawn: the explicit HTR-10 core, the
lattice and random TRISO pebbles, and the region beds. It says nothing about
geometries these examples do not build.
