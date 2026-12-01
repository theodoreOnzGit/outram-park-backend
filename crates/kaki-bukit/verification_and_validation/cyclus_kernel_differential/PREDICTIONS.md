# Predictions: kaki-bukit kernel modules vs libcyclus at the pinned commit

> Research, education and V&V only. AI-assisted draft: unreviewed by a human.

Written 2026-12-01 from reading the port (`src/`) and upstream
(`upstream_source/cyclus/src/`, commit `d4faab7`) **before** any comparison
was run. The harness had not been built when this file was committed.
Extends `../cyclus_differential_gh1431/` (which covered enrichment, `KahanSum`,
one `comp_math` case and decay); nothing here repeats it.

"Bit-identical" means equal `f64` bit patterns. A miss against a prediction is
a finding and is reported as such, not re-predicted.

| # | port routine | upstream | prediction | why |
|---|---|---|---|---|
| P1 | `Nuc::is_nuclide` | `pyne::nucname::isnuclide(int)` | identical for every int `> 10_000_000` and every negative; **differs** on some ints in `1..=10_000_000` (upstream `true`, port `false`) | upstream runs `id()` first, which re-reads small ints as zzaaam, MCNP, cinder or bare-Z forms; the port takes id form only |
| P2 | `Nuc::z/a/m` | `znum/anum/snum` | identical wherever `id(nuc) == nuc` | same integer arithmetic |
| P3 | `Display for Nuc` | `pyne::nucname::name(int)` | **differs** on every metastable id (port `Am242M1`, upstream `Am242M`) and on Z 113/115/117/118 and Z > 118 (upstream throws) | port appends the state number; pyne's element table lacks Nh, Mc, Ts, Og |
| P4 | `Composition::from_atom/from_mass` with masses exported from `pyne::atomic_mass` | `CreateFromAtom/CreateFromMass` + lazy `mass()/atom()` | bit-identical; error outcomes (invalid nuclide, negative quantity) agree | one multiply or divide per nuclide on both sides |
| P5 | `AtomicMasses::MassNumber` | `pyne::atomic_mass` | recorded only; relative difference up to ~0.8 % (H-1), < 0.1 % for actinides | mass defect |
| P6 | `comp_math::{add, sub, sum, normalize, apply_threshold, valid_nucs, all_positive, almost_eq}` | `compmath::*` | bit-identical and identical booleans on finite inputs; **differs on NaN quantities** for `all_positive` and `apply_threshold` | port writes `q >= 0` and `retain(abs > t)`, upstream `!(q < 0)` and `erase if abs <= t`, which part ways only on NaN |
| P7 | `Material::{extract_qty, extract_comp, absorb, transmute}` random sequences, untracked | `Material::CreateUntracked` + same ops | bit-identical quantities and compositions **when every distinct composition value is a distinct upstream object**; differs (low bits) when two distinct upstream objects hold equal values | upstream compares `Composition::Ptr` by address, the port by value, so the port skips the normalise/subtract arithmetic upstream performs |
| P8 | same | same | **differs** in acceptance: negative extraction (upstream accepts and grows the source, port refuses); default unit value (upstream NaN, port 1.0); zero-total absorb (upstream unit value NaN, port keeps the old one) | port hardenings |
| P9 | `Product::{extract_qty, absorb}` | `Product::{Extract, Absorb}` | bit-identical; same P8-style divergences | |
| P10 | `ResBuf` random op sequences | `toolkit::ResBuf<Material>` | bit-identical on `quantity`, `count`, popped quantities; **`push_all` quantity differs by an ulp in some cases** | upstream adds the batch total once (`qty_ += tot_qty`), the port adds each resource in turn |
| P11 | `ResBuf` failure outcomes | same | agree on over-capacity push, over-quantity pop, `pop_n` > count, empty pop; **differ** on negative `pop_qty` (upstream returns nothing, port errors) and NaN capacity (upstream accepts) | |
| P12 | `mat_query::{mass_frac, atom_frac, mass}` | `MatQuery::*` | **not bit-identical in a fraction of cases** (~1 ulp) | port computes `x / sum`, upstream `x * (1 / sum)` via `Normalize` |
| P13 | `mat_query::amount` | `MatQuery::Amount` | **not bit-identical in some cases** | port sums with `KahanSum`, upstream with a plain loop |
| P14 | `mat_query::{atom_frac_of, mass_frac_of, almost_eq, moles}` | same | `atom_frac_of`, `almost_eq` identical; `mass_frac_of`, `moles` inherit P12 | |
| P15 | `Position::{latitude, longitude}` | same | bit-identical | same floor/pow arithmetic, `pow(10, 6)` exact |
| P16 | `Position::distance` | `Position::Distance` | **not bit-identical**; worst relative difference < 1e-13 away from coincident/antipodal points | port premultiplies `PI/180`, upstream computes `x*PI/180`; PETIR `sin/cos/atan2/powf` vs glibc |
| P17 | `Position::new` invalid | `Position(lat, lon)` | **differs**: upstream warns and stores a sentinel, port errors | port hardening |
| P18 | `SymFunction` linear, piecewise | `LinearFunction`, `PiecewiseFunction` | bit-identical | |
| P19 | `SymFunction` exponential | `ExponentialFunction` | identical in most cases, worst 1 ulp of `exp` | PETIR `exp` vs glibc `exp` |
| P20 | `Commodity` ordering | `CommodityCompare` | identical on every pair | both byte-lexicographic |
| P21 | `TotalInvTracker` | `toolkit::TotalInvTracker` | bit-identical | same summation order |
| P22 | `DecayData::from_half_life(pyne::half_life)` | `pyne::decay_const` | bit-identical | both `ln 2 / t_half` |
| P23 | `decay_material` | `Material::Decay` (untracked) | **differs**: composition to CRAM48-vs-CRAM14 level (< 1e-10 relative on major nuclides); upstream keeps the quantity fixed, the port rebuilds it from atoms (difference = physical mass change, ~1e-6..1e-3); upstream skips the step entirely when no nuclide changes by >= 1e-4, the port always decays | three documented-or-not design differences |
| P24 | `UniformTaylor::solve` | `UniformTaylor::MatrixExpSolver` | **not bit-identical**; worst relative < 1e-12 | upstream holds the series in `long double` |
