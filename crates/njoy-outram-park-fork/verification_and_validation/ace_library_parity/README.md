# Whole-library ACE parity with NJOY2016.80 (gh:#2249)

**Question.** For every ENDF/B-VIII.0 neutron and thermal tape, is the ACE table
from `njoy-outram-park-fork` bit for bit the table NJOY2016 writes from the same
tape and the same input deck?

Research, education and V&V only (`RESPONSIBLE_USE.md`).

## Methodology

- **Reference:** NJOY2016.80, commit `ab27c6414a0f25b173f2b637e6dc7e428fdaff00`,
  the version this crate was synced to (`upstream_source/README.md`), built from
  its own sources with gfortran (13.3 here), `CMAKE_BUILD_TYPE=Release`, Linux.
- **Data:** the NNDC ENDF/B-VIII.0 zips, 557 neutron tapes
  (sha256 `a1cced11710eb36690c5ad7b64d414465c5849f5428904049c864e9beca28894`)
  and 34 thermal tapes
  (sha256 `042552d380e7fc3a1e7db948523b317ebaff260a08f5c8a786e94918e6e838f8`).
- **Deck:** the one OpenMC 0.16.0 writes, the same text given to both codes.
  Neutron: RECONR, BROADR, HEATR (local photons), HEATR (non-local), GASPR,
  PURR (20 bins, 64 ladders), ACER, at 293.6 K and tolerance 0.001. Thermal:
  RECONR, BROADR, THERMR, ACER (`iwt = 2`, 16 bins) at the tape's first
  temperature. Neutron ACER is asked for Type 2 instead of Type 1, so no digit
  is rounded away; NJOY2016 writes thermal tables only as Type 1.
- **Criterion:** the ACE files are equal byte for byte. No tolerance. Each tape
  gets one record: `identical`, `differs` (byte count and first offset),
  `njoy failed` or `port failed` (exit code and message).
- **Run it:** `ace_sweep.py` (usage in its docstring), or on demand in GitHub
  Actions: `.github/workflows/njoy-ace-parity.yml`, 8 shards, which fails unless
  all 591 records are present and `identical`.
- **In the normal suite:** `tests/ace_deck_parity_vs_njoy2016.rs` runs sixteen
  tapes, covering most of the defects below, against NJOY2016.80's bytes.

## Results

**All 591 tables are byte-identical to NJOY2016.80's** (2026-12-31, port at
`e732bfcb`, GitHub Actions run 52918512111, x86_64 Linux).

| set | tapes | identical | ACE bytes compared |
|---|---|---|---|
| neutron (Type 2) | 557 | 557 | 2,012,967,412 |
| thermal (Type 1) | 34 | 34 | 941,743,899 |

Summed over the tapes, NJOY2016 took 2.5 h and the port 5.5 h (CI runners,
two tapes at a time, so the times indicate size, not a benchmark). The one
record per tape, with each table's size and SHA-256, is
[`results_2026-12-31.jsonl`](results_2026-12-31.jsonl). No tape needed the one
exception the maintainer allowed (NJOY failing on boron): B-10 and B-11 are
identical.

The crate's own suite on the same code, run under the 12 GB cap
(`scripts/test.sh --no-fail-fast`): 1696 passed, 0 failed, 21 ignored.

### What differed and was fixed (2026-12-31)

| tapes | cause in the port | upstream |
|---|---|---|
| n-1, H-3, He-4 | ACER's threshold index for a section tabulated on the union grid | `acefc.f90:1772-1830` (`gety1`) |
| O-18 | BROADR used MF=1's `awr`; NJOY takes MF=3/MT=2's | `broadr.f90:439-444` |
| Ar-37 | RECONR's same-energy tolerance had a floor of 1 below 1 eV, merging `1.000000e-4` and `1.000001e-4` | relative tolerance in `reconr.f90` |
| Ne-22 | PURR's ladder span took the plain smallest spacing; NJOY caps it at 1e5 eV | `purr.f90:1864-1867` |
| B-11 | NJOY's `izap` is never reset, so the second HEATR run starts with the first's and uses it as the Kalbach projectile for one panel | `heatr.f90:43`, `:3821` |
| Mo-92, -94, -96, -97, -98 | the evaluation has its own MT=203-207; GASPR's were appended beside them, so the table listed each twice | `gaspr.f90` replaces them |
| Rh-103 | the header AWR was MF=1's; NJOY writes the one `convr` took from the last MF=12 LO=2 section (102.021 against 102.02) | `acefc.f90:4175`, `:4948` |
| Ag-118m1 | MT=4 kept its PENDF value at its first grid point, where `unionx` writes 0 for any section starting above the bottom of the grid (also Cd-106's table differed by the AWR item above) | `acefc.f90:1800` |
| Ne-20 | angular blocks 1525 words short; identical after the fixes above (which one was not isolated) | |
| Pu-245 | delayed ν̄ (MT=456) read although the tape has no MT=455 | `acefc.f90:5017`, `:5278` |
| Nd-150 | a redundant sum started one grid point low: `emerge`'s start rule depends on the order of its parts | `reconr.f90:4888-4891` |
| Nd-144 | PURR's random number divided by 2³¹ − 1 instead of multiplying by its reciprocal | `purr.f90` `rann` |
| Pb-206 | a repeated MT=1 energy was not nudged down on BROADR's union grid, losing one energy | `broadr.f90:483` |
| Yb-170 to -174, Hf-181, -182 | MT=3 was not rebuilt as a sum, and not kept, where MF=12/MT=3 exists | `reconr.f90:589-591`, `:4872-4876`; `acefc.f90:1713` |
| Th-232, Pa-233 | fission given in MF=6 with no MF=5 got no emission law | `acefc.f90:5916`, `:7276-7277` |
| Fe-56 (thermal) | Bragg edges were rebuilt from `S(E)` alone, keeping one more than `aceth` near `emax`; it now walks THERMR's coherent column | `aceth.f90:188-214` |
| Pt-192 | PURR's parameters were zero, not extrapolated, below a J-state's first tabulated energy, so the ladder never advanced and allocated without limit | `purr.f90` `intr2`, `intrf2` |

The B-11 case is **upstream behaviour reproduced, not correct physics**: in
NJOY2016.80 the (n,2n) heating of the lowest MF=6 panel depends on whether
another HEATR run preceded it. ~~The deck route does the same
(`heatr::HeatrCarry`)~~ **CHANGED 2026-12-31 (gh:#2250)**: the deck route
reproduces it only when asked (`heatr::HeatrIzapCarry::Njoy201680Bug`,
`njoy-deck --njoy2016.80-izap`, which the sweep and the parity gate pass);
the default starts each HEATR run clean, and B-11's table then differs from
NJOY2016.80's in 31 eight-byte words.

### NJOY2016.79 against 2016.80

The issue first named `ac5adf5` (2016.79). Ca-40 and Cl-37 differ between
2016.79 and this port and match 2016.80: 2016.80 changed `bigeta` in
`samm.f90` (upstream #415). `acefc.f90`'s `acelf6` and `vers.f90` are the other
two source changes.

## Limits

- Linux x86_64 only.
- One temperature per tape, and OpenMC's deck only: other NJOY options are not
  covered by this sweep.
- The BROADR `awr` and HEATR carry-over fixes are in the **deck route**. The
  typed route (`process::ace`) was not changed or swept.
- The HDF5 parity records (`../hdf5_from_ace/`) were taken with 2016.79.
