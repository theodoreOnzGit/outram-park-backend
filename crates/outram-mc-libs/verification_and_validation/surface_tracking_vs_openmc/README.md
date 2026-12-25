# Surface normals, reflection and region distances vs OpenMC (gh:#2205, gh:#2213)

Research, education and V&V only.

## Methodology

`openmc_inputs/driver.cpp` calls `libopenmc.so` (OpenMC v0.16.0 `617d35a`,
the committed `reference-data/ace/openmc-bit-parity` build) with PETIR's maths
shim preloaded, and writes `reference.txt` (hex bits): `Surface::normal`,
`reflect`, `diffuse_reflect` for the 15 surface kinds (3000 points), and
`Region::distance` for seven simple, union, complement and mixed regions
(7068 calls, including second flights that start on a surface).
`tests/surface_tracking_vs_openmc.rs` builds the same surfaces and regions with
the `outrammc` API and compares bit for bit. `OPENMC_PREFIX=... openmc_inputs/run.sh`
regenerates the reference.

## Results (2026-12-24, x86_64 Linux)

Everything identical after the fixes below. The C++ cases `Find boundary after
virtual surface crossings` and `Ignore roundoff-scale virtual surface
crossings` (`test_region.cpp`) pass with upstream's expected values.

First run, before the fixes: `normal` and `Region::distance` already identical;

| routine | differed | cause | fix |
|---|---|---|---|
| `reflect` | cones, quadric, tori: 84 to 165 of 200 | unit normal used | upstream's unnormalised normal for every kind |
| `diffuse_reflect` | sphere, cylinders, cones, quadric: 51 to 67 of 200 | normal normalised twice | normalised once |
| `diffuse_reflect` | z-plane: 200 of 200 | `rotate_direction`'s branch for a direction along +-z is not `rotate_angle`'s | calls `rotate_angle_openmc` |

Also changed, by reading `WhiteBC::handle_particle`: a white boundary now
normalises the outgoing direction and leaves the particle on the surface (it
was nudged 1e-9 cm).

## Not covered

- Periodic and albedo boundaries.
- ~~A corner of two reflective surfaces: this port composes both reflections in
  one crossing (`compose_corner_reflection`), OpenMC reflects one at a time.
  Not compared.~~ **CORRECTED 2026-12-25:** the composition was removed on
  2026-12-24 (gh:#2201); corners are compared bit for bit in
  `tests/openmc_corner_decks.rs`.
- `rotate_direction` still differs from `rotate_angle` along +-z. Multigroup
  transport and `slowing_down` call it; continuous-energy transport does not.
