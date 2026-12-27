# Maximum error of PETIR's maths against the standard library

**Test:** `tests/std_max_error.rs`. **CI:** `.github/workflows/petir-std-error.yml`,
run 52030622261, commit `1df1cbd4f`, 2026-12-27 (the `specfunc::gamma` row:
run 52035283939, commit `b6f1f4aca`, after the fix in finding 6), rustc 1.99.1, release build,
CPU only. All 7 tests pass on all 9 platforms; none is skipped or ignored.
**AI-written, not yet reviewed by a human.**

## Methodology

Every PETIR function with a counterpart in Rust's `std` is compared with it,
and `erf`, `erfc`, `tgamma`, `lgamma` with the platform C library. Inputs per
function, deterministic: 1 000 000 bit patterns spread over the ordered floats
of its domain, 1 000 000 values uniform in the part within [-100, 100], and
special points (zeros, subnormals, multiples of pi/2, overflow limits,
infinities, NaN) with 64 neighbours each. Two-argument functions take random
pairs and all pairs of special points.

- **ulp:** number of floats between the two results.
- **eps:** `|a - b| / max(|b|, 1) / EPSILON`, for functions that cross zero
  away from 0.
- **(n)** after a value: n inputs where one side is NaN or infinite and the
  other is not, or the signs differ. They are not part of the maximum.
- **Bound asserted:** per row, the largest value in that row of the tables
  below (and the largest (n)), in `BOUNDS`.

The numbers are **observed** maxima over these samples, not proven bounds. The
reference is the platform library, which is not exact, so a row measures the
difference between the two.

## Platforms

| name | runner | system |
|---|---|---|
| linux-x86_64-glibc | ubuntu-latest | `Linux 7.0.0-1024-azure` |
| linux-aarch64-glibc | ubuntu-24.04-arm | `Linux 7.0.0-1020-azure` |
| linux-i686-glibc | ubuntu-latest | `Linux 7.0.0-1024-azure` |
| linux-x86_64-musl | ubuntu-latest | `Linux 7.0.0-1021-aws` |
| windows-x86_64-msvc | windows-latest | `MINGW64_NT-10.0-26100 3.6.12-d25c02bd.x86_64` |
| windows-aarch64-msvc | windows-11-arm | `MINGW64_NT-10.0-26200-ARM64 3.6.12-d25c02bd.x86_64` |
| macos-aarch64 | macos-latest | `Darwin 25.6.0` |
| macos-x86_64 | macos-15-intel | `Darwin 24.6.0` |
| wasm32-wasip1 | ubuntu-latest | `Linux 7.0.0-1024-azure` |

## Findings

1. **Elementary `f64` functions agree closely everywhere:** `sqrt`, rounding,
   `rem_euclid`, `mul_add` exactly; `exp`, `exp2`, `ln`, `ln_1p`, `log2`,
   `powf`, `hypot`, inverse trig and `atan2` within 1 ulp; `log10`, `cbrt`,
   `exp_m1`, hyperbolics within 2; `sin`, `cos` within 3; `tan`, `log(base)`,
   `erf` within 4; `erfc` within 7.
2. **`atanh` near -1: `std` is inaccurate, not PETIR.** At
   `x = -0.9999999999999999`, `std` gives -18.368; the exact value is -18.715,
   which `std` itself returns as `-atanh(-x)`. PETIR agrees with the exact value.
3. **`tgamma`, `lgamma` at negative arguments** differ by many orders more on
   Windows (and `lgamma` on macOS) than on Linux, where they are within 9 ulp
   and 6 eps. PETIR's code is the same on all platforms, so the difference is
   in the platform library. Checked at one point, `tgamma(-99.99999999999999)`:
   the pole's leading term `1/(100! d)`, `d = x + 100`, gives 7.540083334884e-145,
   which PETIR matches to 6.5e-14 (the size of the next term). Windows, 3.9e13
   ulp away, is the wrong one there. **The other points are not checked against
   a high-precision reference.**
4. **`powi` on Windows** differs when the power is very small (e.g.
   `8.48^-332`): PETIR squares and multiplies then takes one reciprocal, so an
   intermediate overflows and the result flushes to 0. Elsewhere `std` does
   the same and the two agree bit for bit. In `f32` this is 1017 inputs.
5. **`specfunc::sin_gsl` / `cos_gsl`** are within 1 eps to `|x| = 1e6`, degrade
   to 2.8e14 eps (about 0.06 absolute) by 1e15, and beyond about 1e16 return
   values far outside [-1, 1] (e.g. `sin_gsl(1e20)` = 9.2e41). No bound is
   asserted there. **This is GSL's own behaviour:** bit-identical to GSL 2.7.1
   at about 400 000 points, these included (below).
6. **`specfunc::gamma`** returns `+inf` from `x = 171.0` (GSL's limit), while C
   is finite to about 171.62, and `0` where the true value is subnormal (near
   `x = -170.6`), which is the 4.2e15 ulp in the table. GSL does both.

**Is the GSL port wrong?** Checked 2026-12-27 on Linux x86-64 against
`libgsl-dev` 2.7.1 (Ubuntu), a one-off comparison, not a committed test:

| function | points | result |
|---|---|---|
| `sin_gsl`, `cos_gsl` | 399 915 | all bit-identical |
| `gamma`, `x >= 0` | 199 884 | 14 908 differ, worst 1.1e-15 relative |
| `gamma`, `-169 < x < 0` | 144 210 | 14 842 differ, worst 1.1e-15 |
| `gamma`, `x <= -169` | 7 269 | 91 differ, worst 1.1e-13 |
| `gamma`, `x < -2^31`, integers included | 48 542 | differ on 47 695: GSL returns `0`, PETIR `NaN` |

The small differences are expected from glibc's `exp`/`pow`/`sin` against
PETIR's (`tests/gsl_specfunc_code_to_code.rs` reports bit identity when GSL is
linked to PETIR's maths; not rerun here). The table is the comparison **before** the fix below. In the last row, 47 601
are integers (poles): PETIR returns `NaN`, as GSL itself does for smaller
negative integers; GSL's `0` comes from casting `floor(x + 0.5)` to `int`,
undefined beyond the `int` range. The other 94 are not poles, where PETIR
returned `NaN` and GSL `0`, the underflowed true value. **Fixed 2026-12-27**
in `gamma_e` (maintainer: "Fix departure"): rerun on 21 193 non-integer points
below `-2^31 + 2`, 0 differ.

7. **`wgsl::mirror_erf::erf` / `erfc` return NaN at very large `|x|`** (from
   somewhere above 1e7, and at infinity) where C gives ±1, 0 or 2. **A defect
   in PETIR**, recorded here and not fixed (source changes were out of scope).
   The WGSL shader it mirrors is **not checked**.
8. The `f32` special-function mirrors are far less accurate than the kernels:
   `erfc` up to 67 ulp, `gamma` up to 244 ulp.

9. **`f32` `hypot` on Windows** at `(6.19e34, f32::MAX)`: one side is finite
   and the other infinite (the `(1)` in the table). The exact result is just
   above `f32::MAX` by less than half an ulp, so correct rounding, which PETIR's
   CORE-MATH port does, gives `f32::MAX`. The other eight platforms agree.

## `f64` elementary functions

| function | unit | L x86-64 | L arm64 | L i686 | musl | Win x86-64 | Win arm64 | mac arm64 | mac x86-64 | wasm32 |
|---|---|---|---|---|---|---|---|---|---|---|
| `Real<f64>::acos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::acosh` | ulp | 2 | 1 | 2 | 1 | 2 | 2 | 2 | 2 | 1 |
| `Real<f64>::asin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::asinh` | ulp | 2 | 1 | 2 | 1 | 1 | 1 | 2 | 2 | 1 |
| `Real<f64>::atan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::atan2` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::atanh` | ulp | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 | 9.8e+13 |
| `Real<f64>::atanh \|x\|<=0.5` | ulp | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 |
| `Real<f64>::cbrt` | ulp | 0 | 0 | 0 | 1 | 2 | 2 | 1 | 1 | 1 |
| `Real<f64>::ceil` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::cos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `Real<f64>::cosh` | ulp | 2 | 2 | 2 | 2 | 2 | 2 | 1 | 1 | 2 |
| `Real<f64>::exp` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::exp2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::exp_m1` | ulp | 1 | 1 | 1 | 0 | 2 | 2 | 1 | 1 | 0 |
| `Real<f64>::floor` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::fract` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::hypot` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::ln` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::ln_1p` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::log` | ulp | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 |
| `Real<f64>::log10` | ulp | 2 | 2 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f64>::log2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::mul_add(c=-xy)` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::mul_add(c=0.1)` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::powf` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f64>::powi \|n\|<=1000` | ulp | 0 | 0 | 0 | 0 | 1.1e+15 | 1.1e+15 | 0 | 0 | 0 |
| `Real<f64>::powi \|n\|<=16` | ulp | 0 | 0 | 0 | 0 | 13 | 13 | 0 | 0 | 0 |
| `Real<f64>::rem_euclid` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::round` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::sin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `Real<f64>::sin_cos.0` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `Real<f64>::sin_cos.1` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `Real<f64>::sinh` | ulp | 2 | 2 | 2 | 1 | 2 | 2 | 2 | 2 | 1 |
| `Real<f64>::sqrt` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f64>::tan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 3 | 4 | 0 |
| `Real<f64>::tanh` | ulp | 2 | 2 | 2 | 0 | 2 | 2 | 2 | 2 | 0 |
| `Real<f64>::trunc` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `RealMath<f64>::r_acos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_asin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_atan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_atan2` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_cbrt` | ulp | 0 | 0 | 0 | 1 | 2 | 2 | 1 | 1 | 1 |
| `RealMath<f64>::r_cos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `RealMath<f64>::r_cosh` | ulp | 2 | 2 | 2 | 2 | 2 | 2 | 1 | 1 | 2 |
| `RealMath<f64>::r_exp` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_exp2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f64>::r_exp_m1` | ulp | 1 | 1 | 1 | 0 | 2 | 2 | 1 | 1 | 0 |
| `RealMath<f64>::r_hypot` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f64>::r_ln` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_ln_1p` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_log10` | ulp | 2 | 2 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_log2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f64>::r_powf` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f64>::r_powi \|n\|<=1000` | ulp | 0 | 0 | 0 | 0 | 1.1e+15 | 1.1e+15 | 0 | 0 | 0 |
| `RealMath<f64>::r_sin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `RealMath<f64>::r_sin_cos.0` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `RealMath<f64>::r_sin_cos.1` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `RealMath<f64>::r_sinh` | ulp | 2 | 2 | 2 | 1 | 2 | 2 | 2 | 2 | 1 |
| `RealMath<f64>::r_tan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 3 | 4 | 0 |
| `RealMath<f64>::r_tanh` | ulp | 2 | 2 | 2 | 0 | 2 | 2 | 2 | 2 | 0 |
| `real::atan2` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `real::cbrt` | ulp | 0 | 0 | 0 | 1 | 2 | 2 | 1 | 1 | 1 |
| `real::cos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `real::erf` | ulp | 1 | 1 | 1 | 1 | 4 | 3 | 3 | 3 | 1 |
| `real::erfc` | ulp | 3 | 4 | 3 | 4 | 5 | 5 | 7 | 7 | 4 |
| `real::exp` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `real::hypot` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `real::lgamma` | eps | 5.5 | 6 | 5.5 | 4 | 1.0e+11 | 1.0e+11 | 6.0e+13 (2) | 6.0e+13 (2) | 4 |
| `real::ln` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `real::log10` | ulp | 2 | 2 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `real::powf` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `real::powi \|n\|<=1000` | ulp | 0 | 0 | 0 | 0 | 1.1e+15 | 1.1e+15 | 0 | 0 | 0 |
| `real::powi \|n\|<=16` | ulp | 0 | 0 | 0 | 0 | 13 | 13 | 0 | 0 | 0 |
| `real::sin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 3 | 0 |
| `real::tanh` | ulp | 2 | 2 | 2 | 0 | 2 | 2 | 2 | 2 | 0 |
| `real::tgamma` | ulp | 8 | 9 | 8 | 8 | 3.9e+13 | 3.9e+13 | 662 | 662 | 8 |

## `f32` elementary functions

| function | unit | L x86-64 | L arm64 | L i686 | musl | Win x86-64 | Win arm64 | mac arm64 | mac x86-64 | wasm32 |
|---|---|---|---|---|---|---|---|---|---|---|
| `Real<f32>::acos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::acosh` | ulp | 2 | 1 | 2 | 2 | 2 | 2 | 2 | 2 | 2 |
| `Real<f32>::asin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::asinh` | ulp | 2 | 2 | 2 | 2 | 1 | 1 | 2 | 2 | 2 |
| `Real<f32>::atan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::atan2` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 2 | 2 | 0 |
| `Real<f32>::atanh` | ulp | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 | 7.8e+04 |
| `Real<f32>::cbrt` | ulp | 0 | 0 | 0 | 0 | 2 | 2 | 0 | 0 | 0 |
| `Real<f32>::ceil` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::cos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::cosh` | ulp | 1 | 2 | 1 | 2 | 1 | 1 | 1 | 1 | 2 |
| `Real<f32>::exp` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f32>::exp2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f32>::exp_m1` | ulp | 1 | 1 | 1 | 0 | 3 | 2 | 1 | 1 | 0 |
| `Real<f32>::floor` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::fract` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::hypot` | ulp | 0 | 0 | 0 | 1 | 0 (1) | 0 (1) | 0 | 0 | 1 |
| `Real<f32>::ln` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f32>::ln_1p` | ulp | 1 | 1 | 1 | 0 | 1 | 2 | 1 | 1 | 0 |
| `Real<f32>::log` | ulp | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 |
| `Real<f32>::log10` | ulp | 1 | 2 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::log2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f32>::mul_add(c=-xy)` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::powf` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `Real<f32>::powi \|n\|<=16` | ulp | 0 | 0 | 0 | 0 | 2.1e+06 (1017) | 2.1e+06 (1017) | 0 | 0 | 0 |
| `Real<f32>::rem_euclid` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::round` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::sin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::sin_cos.0` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::sin_cos.1` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::sinh` | ulp | 2 | 2 | 2 | 1 | 2 | 2 | 2 | 2 | 1 |
| `Real<f32>::sqrt` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `Real<f32>::tan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `Real<f32>::tanh` | ulp | 2 | 3 | 2 | 0 | 2 | 2 | 2 | 2 | 0 |
| `Real<f32>::trunc` | ulp | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| `RealMath<f32>::r_acos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_asin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_atan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_atan2` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 2 | 2 | 0 |
| `RealMath<f32>::r_cbrt` | ulp | 0 | 0 | 0 | 0 | 2 | 2 | 0 | 0 | 0 |
| `RealMath<f32>::r_cos` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_cosh` | ulp | 1 | 2 | 1 | 2 | 1 | 1 | 1 | 1 | 2 |
| `RealMath<f32>::r_exp` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f32>::r_exp2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f32>::r_exp_m1` | ulp | 1 | 1 | 1 | 0 | 3 | 2 | 1 | 1 | 0 |
| `RealMath<f32>::r_hypot` | ulp | 0 | 0 | 0 | 1 | 0 (1) | 0 (1) | 0 | 0 | 1 |
| `RealMath<f32>::r_ln` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f32>::r_ln_1p` | ulp | 1 | 1 | 1 | 0 | 1 | 2 | 1 | 1 | 0 |
| `RealMath<f32>::r_log10` | ulp | 1 | 2 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_log2` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f32>::r_powf` | ulp | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `RealMath<f32>::r_powi \|n\|<=16` | ulp | 0 | 0 | 0 | 0 | 2.1e+06 (1017) | 2.1e+06 (1017) | 0 | 0 | 0 |
| `RealMath<f32>::r_sin` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_sin_cos.0` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_sin_cos.1` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_sinh` | ulp | 2 | 2 | 2 | 1 | 2 | 2 | 2 | 2 | 1 |
| `RealMath<f32>::r_tan` | ulp | 1 | 1 | 1 | 0 | 1 | 1 | 1 | 1 | 0 |
| `RealMath<f32>::r_tanh` | ulp | 2 | 3 | 2 | 0 | 2 | 2 | 2 | 2 | 0 |
| `real::hypotf` | ulp | 0 | 0 | 0 | 1 | 0 (1) | 0 (1) | 0 | 0 | 1 |

## Special functions

| function | unit | L x86-64 | L arm64 | L i686 | musl | Win x86-64 | Win arm64 | mac arm64 | mac x86-64 | wasm32 |
|---|---|---|---|---|---|---|---|---|---|---|
| `mirror_erf::erf` | ulp | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) | 4 (402779) |
| `mirror_erf::erf \|x\|<=1e7` | ulp | 4 | 4 | 4 | 4 | 5 | 5 | 4 | 4 | 4 |
| `mirror_erf::erfc` | ulp | 64 (402779) | 65 (402779) | 64 (402779) | 65 (402779) | 64 (402779) | 64 (402779) | 64 (402779) | 64 (402779) | 65 (402779) |
| `mirror_erf::erfc -10..9` | ulp | 64 | 65 | 64 | 65 | 67 | 67 | 64 | 64 | 65 |
| `mirror_gamma::gamma 0.5..34` | ulp | 244 | 244 | 244 | 244 | 241 | 241 | 244 | 244 | 244 |
| `mirror_gamma::gamma x>=0` | ulp | 227 (518) | 229 (518) | 227 (518) | 227 (518) | 229 (518) | 229 (518) | 227 (518) | 227 (518) | 227 (518) |
| `mirror_gamma::lngamma x>=0.5` | eps | 16.4 | 16.4 | 16.4 | 16.4 | 16.4 | 16.4 | 16.4 | 16.4 | 16.4 |
| `specfunc::cos_gsl \|x\|<=100` | eps | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 |
| `specfunc::cos_gsl \|x\|<=1e15` | eps | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) | 2.7e+14 (17) |
| `specfunc::cos_gsl \|x\|<=1e6` | eps | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 1 | 0.5 |
| `specfunc::erf` | ulp | 1 | 1 | 1 | 1 | 4 | 3 | 3 | 3 | 1 |
| `specfunc::erfc` | ulp | 3 | 4 | 3 | 4 | 5 | 5 | 7 | 7 | 4 |
| `specfunc::gamma` | ulp | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) | 4.2e+15 (134) |
| `specfunc::gamma x>=0` | ulp | 33 (135) | 34 (135) | 33 (135) | 32 (135) | 33 (135) | 33 (135) | 33 (135) | 33 (135) | 32 (135) |
| `specfunc::ln_gamma` | eps | 17 | 17 | 17 | 17 | 17.5 | 17 | 16.5 | 16.5 | 17 |
| `specfunc::sin_gsl \|x\|<=100` | eps | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 |
| `specfunc::sin_gsl \|x\|<=1e15` | eps | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) | 2.8e+14 (16) |
| `specfunc::sin_gsl \|x\|<=1e6` | eps | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 0.5 | 1 | 0.5 |

## Lean proof draft

`lean/` holds a Lean 4 draft written by ChatGPT and recorded on 2026-12-27 (see
`lean/README.md`). CI (`petir-lean.yml`, run 52030622240) builds it: it
compiles, after one line added by Claude, with no `sorry`, `admit` or declared
axiom. Its lemmas are elementary (a distance on encodings, consequences of an
assumed `exp`/`log` bound over the reals, exact residual algebra). **None says
anything about PETIR's Rust code or the errors above.** Follow-up: gh:#2237.
