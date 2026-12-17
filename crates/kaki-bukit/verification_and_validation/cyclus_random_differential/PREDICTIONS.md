<!-- SPDX-License-Identifier: AGPL-3.0-only -->
# Predictions: CYCLUS `RandomNumberGenerator` port vs libcyclus d4faab7 (gh:#2016)

Written and committed **before** the harness was first run and before any
comparison. Reference: libcyclus at d4faab7, built Release (`-O3 -DNDEBUG`)
against the Boost headers in the `cyb` env, which are **Boost 1.85.0**
(`BOOST_VERSION 108500`), not 1.90 as the task brief says; the port follows
the 1.85 headers.

## What is compared

Every value drawn, as a bit pattern, after `RandomNumberGenerator::Initialize`
with a given seed, for: `random()`, `random_01`, `random_uniform_int`,
`random_uniform_real`, `random_normal_real`, `random_normal_int`,
`makeNormalDist`, and every distribution wrapper's `sample()`
(Fixed/Uniform/Normal double; Fixed/Uniform/Normal/Binomial/NegativeBinomial/
Poisson/Exponential/Binary int), several parameter sets and seeds, 1000 draws
per block, plus one interleaved block mixing all of them on one stream.

## Predictions

| routine | prediction | why |
|---|---|---|
| `mt19937` raw (`random()`) | bit-identical, every seed incl. 0, 2^32-1, a 64-bit seed (truncated to 32 bits by `seed(const uint32_t&)`) and a negative deck seed (sign-extended to `uint64_t`, then truncated) | integer arithmetic only |
| `random_01` / `uniform_01` | bit-identical | `x * 2^-32`, exact |
| `uniform_real_distribution` (wrapper and `random_uniform_real`) | bit-identical, including the halving branch for `[-1e308, 1e308]` | one division, one multiply, one add; no FMA on x86-64 baseline (no `-march` in the build) |
| `uniform_int_distribution` | bit-identical, incl. full `int` range and `min == max` | integer bucket rejection |
| `normal_distribution` (ziggurat) | bit-identical on all draws that do not reach `f(x) = exp(-x²/2)`; on those, identical unless PETIR's `exp` (ARM optimized-routines, the code glibc ships) and glibc's `exp` differ in the last bit **and** that flips `y < f(x)`; expect 0 such flips in ~10⁵ draws | tables are the same decimal literals; the only libm call is `exp` |
| tail of the normal (i = 0) | bit-identical | two exponential draws, no libm |
| `exponential_distribution` | bit-identical (same `exp` caveat) | |
| `poisson_distribution`, mean < 10 (inversion) | bit-identical | one `exp(-mean)` at construction; PETIR `exp` == glibc `exp` expected |
| `poisson_distribution`, mean >= 10 (PTRD) | bit-identical; a `log` last-bit difference could flip one acceptance, expected 0 | `sqrt` exact; `log` ARM vs glibc same algorithm |
| `binomial_distribution` inversion (m < 11) | bit-identical | `pow` at construction (ARM vs glibc same algorithm) |
| `binomial_distribution` BTRD (m >= 11) | bit-identical (same `log` caveat) | |
| `negative_binomial_distribution` (gamma–Poisson) | k = 1: bit-identical (gamma with alpha 1 is an exponential). k > 1: identical unless musl `tan` (PETIR's `Real::tan` goes to the `libm` crate) differs from glibc's correctly-rounded `tan` — **this is the most likely place for a difference**; a 1-ulp `tan` difference changes `x` and hence the Poisson mean and can change the integer drawn | `tan` is not on PETIR's ARM route |
| `random_normal_int`, `NormalIntDist` | bit-identical | `lrint` = round half to even, reproduced exactly |
| `BinaryIntDist`, `BinaryDoubleDist` | bit-identical | binomial(1, p) inversion |

## Upstream defects expected to show (read from the source before running)

1. `PoissonDoubleDist(double mean) : dist(mean_)` and `PoissonIntDist` the
   same: the boost distribution is built from the **uninitialised member**
   `mean_`, not the argument, and the `mean_ < 0` check reads the same
   garbage. Undefined behaviour; the harness shows it deterministically by
   placement-new into a buffer pre-filled with a known double. The port uses
   the argument and says so.
2. `PoissonDoubleDist`, `ExponentialDoubleDist` and `BinaryDoubleDist` do not
   override the pure virtual `DoubleDistribution::max()`: the classes are
   abstract and **cannot be instantiated** in C++. The harness therefore
   exercises the boost distributions they wrap through the same `gen_`; the
   port offers them and `max()` returns an error for them.
3. `BinaryDoubleDist::p()` returns the uninitialised `p_success_`;
   `BinomialIntDist::p()` and `NegativeBinomialIntDist::p()` return `int`
   (the probability truncated to 0). Preserved/documented.
4. The generator is a process-wide `static`; `Context` only forwards to it.
