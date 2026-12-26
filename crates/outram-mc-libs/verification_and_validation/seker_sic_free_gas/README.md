# Şeker bed of HTR-10, SiC free gas: geometry pictures and the arm check

**Status:** geometry drawn and checked 2026-12-18. **No k result yet**
(no run has been made; the GitHub workflow `seker-sic-free-gas.yml` is the
intended route). Untrusted AI draft until reviewed.

## Methodology

`examples/seker_bed_sic_free_gas.rs` builds the Şeker bed (with the assembly
builder, `examples/common/seker_bed_model.rs`; ~~the library's
`pebble_beds::htr10::seker` construction~~ since 2026-12-26 the library's is
written with `outrammc` and is bit-identical to it,
`../seker_bed_outrammc/`) twice:

| arm | the SiC layer of every TRISO particle |
|---|---|
| bound (default) | C-in-SiC and Si-in-SiC S(α,β) laws |
| free gas (ablation) | the same composition and density, no bound law |

- **Check 1 (data):** the assembled arms must differ only in the SiC law
  entries, with the same geometry counts.
- **Check 2 (pictures):** drawn from the assembled free-gas geometry with
  `render_material_slice`, one material colour each.

Prediction, written before any run: |Δk| < 100 pcm; the sign is not
predicted.

## Results (2026-12-18, `--geometry-only`, N = 12 layers, 300.15 K)

Hardware: CPU only, 4 cores, Linux, Intel Xeon @ 2.10 GHz, 15.7 GiB RAM
(assembly 1.1 s and 1.3 s, drawing 1.0 s).

- **Check 1 passed.** Each arm has 15 nuclide entries. 5 of the bound arm's
  carry a SiC law and none of the free-gas arm's do. The other 10 entries are
  identical, and so are the geometry counts (40, 28600, 1494, 2).
- **Pictures**, each checked by eye:

| file | shows | checked |
|---|---|---|
| `1_core_xz.png` | x-z through the axis | bed, cone, tube, reflector and bricks in place; no gaps or overlaps |
| `2_bed_xy.png` | x-y at mid-bed (z = 61.8 cm) | the ordered bed fills the cavity; fuel and moderator balls mixed |
| `3_pebble_xy.png` | one fuel ball on a TRISO-centre plane | lattice fills the 2.5 cm zone, stops at its edge, shell clear |
| `4_triso_xy.png` | one TRISO particle | kernel, buffer, IPyC, SiC (free gas), OPyC in order |

A TRISO-centre plane lies (OFFSET_z − 1) × pitch below a ball's centre. The
centre plane itself holds no particle centres, so the slices are taken on
the TRISO plane instead (`layer::triso_pitch_cm`).

The pictures cannot show nuclear data; check 1 covers that.

## Results: transport (2026-12-18, GitHub Actions run 50284488172)

The workflow ran the example with four seeds per arm (N = 12 layers, 300.15 K)
on `CPU only, 4 cores, linux, INTEL(R) XEON(R) PLATINUM 8573C, 15.6 GiB RAM`
(threads: the run's default). Each history took about 1950 to 1985 s of
transport. The rows are in [`seker_sic_free_gas.csv`](seker_sic_free_gas.csv),
copied from the run's `seker-sic-free-gas` artifact. That artifact's pictures
are byte-identical to the ones above.

| seed | k, bound | k, free gas | Δk, free − bound (pcm) | σ of Δk (pcm) |
|---|---|---|---|---|
| 1 | 1.032645 ± 0.001341 | 1.031892 ± 0.001373 | −75 | 192 |
| 2 | 1.032018 ± 0.001266 | 1.031566 ± 0.001273 | −45 | 179 |
| 3 | 1.031754 ± 0.001358 | 1.030368 ± 0.001296 | −139 | 188 |
| 4 | 1.029716 ± 0.001450 | 1.032375 ± 0.001360 | +266 | 199 |

**Δk = +2 pcm, sem 90 pcm over 4 seeds (0.0 σ).**

- **Prediction:** |Δk| < 100 pcm. The mean is consistent with it, but the
  run cannot resolve the effect. The sem is 90 pcm, so the run cannot
  separate the arms at the 100 pcm level. ~~A real shift of up to about
  ±180 pcm (2 sem) is not excluded.~~ **CORRECTED 2026-12-18:** ±180 pcm used a
  normal 2σ. With 4 seeds the sem has 3 degrees of freedom, so the 95 %
  interval is ±t(0.975, 3)·sem = ±3.18 × 90 = **±286 pcm** (−284 to +288).
- **Statistics used.** k and σ per run: the mean over the 120 active
  cycles and its standard error `s/√n`. Inter-cycle correlation is ignored,
  so σ may be low. Per seed, Δk = k_free − k_bound with σ added in
  quadrature, which assumes the two arms are independent. The bound and
  free-gas runs share a seed number, but their histories diverge at the
  first SiC collision, so no correlated-sampling benefit is assumed or
  claimed. Over seeds: the mean of the 4 Δk, with sem = the sample
  standard deviation (n − 1) / √n; "0.0 σ" is mean / sem. Check: the
  seed-to-seed spread, 180 pcm, matches the per-seed σ, 179 to 199 pcm. So
  the cycle-based σ does not visibly underestimate the error here, and the
  inverse-variance mean of the four Δk gives the same ±95 pcm.
- **What it shows:** SiC binding is not a large effect on this bed's k. At
  most it is a few hundred pcm; zero is also consistent with the data.
- **To resolve 100 pcm at 2σ**, the sem must be about 50 pcm or less. That
  needs about 3× the histories per arm, or about 13 seeds at the present
  length. Not run.
