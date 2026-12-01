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

## Second pass: the gaps listed under "Not compared" (G rows)

Written 2026-12-01 **before** `harness_gaps.cc` was built or any port code
for these routines was written. Fixture: `output/gaps.txt`. "Overflow" means
an input for which upstream evaluates a signed-int product or difference that
overflows (undefined behaviour in C++): the compiled reference is not a
meaningful specification there, so the port reports it as an error and the
test counts those inputs separately instead of comparing them.

| # | port routine (new unless noted) | upstream | prediction | why |
|---|---|---|---|---|
| G1 | `nucname::{id, zzaaam, zzzaaa, zzllaaam, mcnp, serpent, nist, cinder, fluka, alara, sza, groundstate, name, isnuclide, iselement}` on ints | `pyne::nucname::*(int)` | identical value or identical exception class (NotANuclide / IndeterminateNuclideForm) on every non-overflow int; the MCNP metastable loop (`float` ratio) identical because both sides divide in binary32 | literal translation of integer control flow; pyne's own element table (no Nh, Mc, Ts, Og) ported verbatim |
| G2 | `nucname::{zzaaam_to_id, zzzaaa_to_id, mcnp_to_id, cinder_to_id, sza_to_id}` | same, int | identical except overflow inputs (common for random ints: e.g. `cinder_to_id` multiplies a 3-digit `zzz` by 10^7) | |
| G3 | `nucname::id_str` and `{zzllaaam, serpent, nist, alara, fluka}_to_id(&str)`, `isnuclide/iselement` on strings | string overloads | identical value or exception class, **including `std::out_of_range`** where upstream calls `last_char`/`substr` on an empty string (e.g. `"-"`, `"AB"` to `zzllaaam_to_id`) | `atoi` reproduced as glibc `strtol` truncated to `int` |
| G4 | `nucname::{state_id_to_id, id_to_state_id}` with a caller-supplied `StateIdMap` (pyne's 922-entry table, exported by the harness; not vendored in `src`) | same | identical; `id_to_state_id` with no match throws (upstream first dereferences `end()` of a `std::map`, which is UB but has no observable effect in the compiled reference) | |
| G5 | `Position::to_iso6709` (three formats) | `Position::ToString` | identical strings, **unless** `core::fmt`'s exact-decimal rounding differs from glibc `printf` on exact binary ties (`%.1f` of the seconds field is the likeliest place) | `std::setprecision(n)` is `%.{n}g`, `fixed` is `%.{n}f` |
| G6 | `res_buf::squash_all` direct (existing) | `toolkit::Squash` (Material and Product overloads) | bit-identical quantity, unit value and composition; empty list and mixed product qualities refused on both sides | same `absorb` path already bit-identical in P7/P10 |
| G7 | `toolkit::commodity_recipe_context::CommodityRecipeContext` | `toolkit::CommodityRecipeContext` | identical query answers and `==` results over random op sequences, including two upstream quirks reproduced deliberately: `commod()`/`out_commod()`/`in_recipe()`/`out_recipe()` insert an empty entry (`operator[]`) that later changes `==`, and `==` compares the commodity *sets* by size only | |
| G8 | `material_decay::{decay, comp, absorb, extract_qty}` (tracked materials, an explicit `DecayClock` in place of a `Context`) | `Material::{Decay, comp, Absorb, ExtractQty}` with a `Context` (test double overriding `time()`) | identical outcomes (decayed or not, errors), quantities and `prev_decay_time` **bit for bit**; mass fractions differ by the CRAM14 (upstream) vs CRAM48 (port) approximation, about 1e-14 absolute, and additionally where upstream returns a **cached** composition from its decay line (a two-step decay answered by an earlier one-step result) | upstream's `Composition::NewDecay` runs `cram.c`'s generated CRAM14 solver on its compiled matrix; the port solves the same matrix (supplied as a `DecayChain`) with PETIR's CRAM48 |
