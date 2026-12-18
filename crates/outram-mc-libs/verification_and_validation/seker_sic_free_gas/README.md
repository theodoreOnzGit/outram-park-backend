# Şeker bed of HTR-10, SiC free gas: geometry pictures and the arm check

**Status:** geometry drawn and checked 2026-12-18. **No k result yet**
(no run has been made; the GitHub workflow `seker-sic-free-gas.yml` is the
intended route). Untrusted AI draft until reviewed.

## Methodology

`examples/seker_bed_sic_free_gas.rs` builds the bed of
`outram_mc_libs::pebble_beds::htr10::seker` twice:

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
