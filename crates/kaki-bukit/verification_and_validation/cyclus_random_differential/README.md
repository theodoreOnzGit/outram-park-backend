<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# `RandomNumberGenerator` vs libcyclus at the pinned d4faab7 (gh:#2016)

Port: `src/random/` (`mod.rs`, `boost_tables.rs`). Test:
`tests/cyclus_random_differential.rs`. Predictions: `PREDICTIONS.md`
(committed before the harness first ran). The archetype-level check, Storage
with every random buy-policy mode through the real CYCLUS binary, is
`../cycamore_differential/storage_random.md`.

## Route

- `harness.cc` links libcyclus built at d4faab7 (`../cycamore_differential/
  build_pinned.sh`: CMake Release, `-O3 -DNDEBUG`, no `-march`) and calls its
  routines unmodified. It is compiled with the same `-O3 -DNDEBUG`, because
  the distribution wrappers are inline in `random_number_generator.h` and so
  are compiled in the harness, as they are in each archetype.
- The Boost headers that build used are **Boost 1.85.0**
  (`BOOST_VERSION 108500` in the `cyb` env), not 1.90 as the task brief said;
  the port translates 1.85.
- `build_and_run.sh` builds and runs it and writes `out.txt` (committed).
- `gen_tables.sh` extracted the Boost tables into `src/random/boost_tables.rs`
  with `sed`; the test checks each against the bit pattern the harness
  printed from the header.
- libm: the harness resolves `exp`/`log`/`pow`/`tan` from the system glibc
  2.39 (Ubuntu); the port uses PETIR (`exp`, `ln`, `powf` on the ARM
  optimized-routines port; `tan` on the `libm` crate; `sqrt` exact).

## Method

Per block: re-seed through `RandomNumberGenerator::Initialize(SimInfo)`,
then 400 draws (2000 for the raw engine) of one routine with one parameter
set; inputs and outputs printed as bit patterns (`out.txt` format in the
harness header). Seeds 20160212 (default), 42, and `uint64_t(-5)`; the raw
engine also 1, 0, 2^32 - 1, 2^32 + 7. One more block draws 4000 times from
twelve routines interleaved on one stream, in an order fixed by a seeded
`std::mt19937_64`. The three double wrappers upstream cannot construct
(`PoissonDoubleDist`, `ExponentialDoubleDist`, `BinaryDoubleDist`: abstract,
no `max()`) and `PoissonIntDist` (built from an uninitialised field) are
exercised through the Boost distribution each wraps, on cyclus's own `gen_`
(reached through the `::RandomTest` friend declaration).

## Results (2026-12-01)

234 blocks, 100 818 draws, plus 4000 interleaved draws and 792 table
entries. **Everything bit-identical, on the first run.**

| routine | blocks | draws | bit-identical | worst |
|---|---|---|---|---|
| `random()` (raw mt19937), 6 seeds | 6 | 12 000 | 12 000 | 0 |
| `random_01` | 3 | 1 200 | 1 200 | 0 |
| `random_uniform_int` (incl. full int range, min == max) | 21 | 8 400 | 8 400 | 0 |
| `random_uniform_real` (incl. ±1e308 halving branch) | 15 | 6 000 | 6 000 | 0 |
| `random_normal_real` | 12 | 4 800 | 4 800 | 0 |
| `random_normal_int` (lrint) | 12 | 4 800 | 4 800 | 0 |
| `makeNormalDist` | 9 | 3 600 | 3 600 | 0 |
| `FixedDoubleDist` | 3 | 9 | 9 | 0 |
| `UniformDoubleDist` | 9 | 3 600 | 3 600 | 0 |
| `NormalDoubleDist` | 12 | 4 800 | 4 800 | 0 |
| Poisson (double), means 0.5–1000 | 18 | 7 200 | 7 200 | 0 |
| exponential (double) | 9 | 3 600 | 3 600 | 0 |
| binary (double) | 9 | 3 600 | 3 600 | 0 |
| `FixedIntDist` | 3 | 9 | 9 | 0 |
| `UniformIntDist` | 9 | 3 600 | 3 600 | 0 |
| `NormalIntDist` | 9 | 3 600 | 3 600 | 0 |
| `BinomialIntDist` (inversion and BTRD) | 21 | 8 400 | 8 400 | 0 |
| `NegativeBinomialIntDist` (k = 1, 3, 10; p = 1) | 18 | 7 200 | 7 200 | 0 |
| Poisson (int) | 18 | 7 200 | 7 200 | 0 |
| `ExponentialIntDist` | 9 | 3 600 | 3 600 | 0 |
| `BinaryIntDist` | 9 | 3 600 | 3 600 | 0 |
| interleaved stream | 1 | 4 000 | 4 000 | 0 |
| Boost tables (normal x/y, exponential x/y, Poisson log k!, binomial fc) | — | 792 | 792 | 0 |

### libm: where PETIR and glibc differ, and why no draw moved

Measured separately (2026-12-01, 10^6 uniform arguments each, PETIR vs
this machine's glibc 2.39 through Rust `std`): `exp` on the normal ziggurat's
`exp(-x²/2)`, `x` in [0, 3.72]: 718 differ (0.07 %, all last bit);
`exp(-x)`, `x` in [0, 7.7]: 691; `ln` on (0, 1000]: 7; `pow(q, 37)`: 745;
`tan(πu)`: **37 228 (3.7 %)**. `exp(1)` (the gamma constant) is identical.

None of these reaches a draw in the comparison because each libm value is
used only in a comparison against an independent uniform (`y < f(x)` in the
ziggurats, the PTRD/BTRD acceptance tests, the gamma rejection test) or,
for `tan` and `pow`, feeds a value that is then rounded to an integer
(gamma → Poisson mean → integer count; `pow` → binomial `q^n` → inversion
count). A 1-ulp difference changes an outcome only when the uniform falls
within that ulp of the bound, probability about 10^-16 per call. The doubles
the wrappers return (uniform, normal, exponential) never pass through a
libm result. So the expected number of differing draws over this test is
~10^-11, consistent with the 0 observed; it is not exactly zero for an
arbitrary stream.

## Upstream defects and quirks found

1. **`PoissonDoubleDist` / `PoissonIntDist` build their Boost member from
   the uninitialised field `mean_`** (`dist(mean_)` in the initialiser list,
   not `dist(mean)`); the `mean_ < 0` check reads the same garbage. With
   `-O3` the harness's `PoissonIntDist(7.0)` reported `mean() = 6.1e64`
   (bits `4d62f10bcd7295d7`) and drew `INT_MIN` every time, even when
   placement-new'd over bytes holding 3.0: undefined behaviour, so not a
   reference. The port uses the argument.
2. **`PoissonDoubleDist`, `ExponentialDoubleDist`, `BinaryDoubleDist` are
   abstract** (no `max()` override): they cannot be constructed. The port
   offers them; `DoubleDist::max` is an error for them.
3. `BinaryDoubleDist::p()` returns the uninitialised `p_success_` (not
   ported); `BinomialIntDist::p()` / `NegativeBinomialIntDist::p()` return
   `int` (the probability truncated; kept as `IntDist::p_truncated`).
4. `random_uniform_int`'s comment says `[low, high)`; Boost's
   `uniform_int_distribution` is `[low, high]` (both ends drawn in the
   harness).
5. `SimInfo::seed` is `uint64_t` but the engine seeds from 32 bits; the deck
   loader reads `int`, the schema allows only non-negative values, so a deck
   reaches 1..2147483647 (0 seeds from the clock).
6. `UniformDoubleDist` / `random_uniform_real` with `min == max` loop forever
   (Boost's `result < max` never holds); preserved, not exercised.
7. The harness first printed two draws inside one `printf` call; GCC
   evaluated them right to left, swapping the order. The harness now draws
   in separate statements (a harness defect, found before any comparison
   was recorded).

## Not covered

- `Context::date_time_int` (seed 0 = "from the clock"): not ported; there is
  no clock in `no_std`.
- `stride` is carried but upstream does not use it in the generator either.
