// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, part 3: `toolkit::position`, `toolkit::symbolic`,
//! `toolkit::commodity` and the `decay` entry points gh:#1431 did not cover,
//! against libcyclus built at the pinned commit (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! As part 1 (`cyclus_kernel_differential_nuclide_comp.rs`): inputs from the
//! harness's fixed-seed generator plus hand-picked edges, outputs from
//! cyclus's own `toolkit::Position`, `LinearFunction`,
//! `ExponentialFunction`, `PiecewiseFunctionFactory`, `CommodityCompare`,
//! `pyne::decay_const`, `Material::Decay` and
//! `UniformTaylor::MatrixExpSolver`, all as bit patterns. Predictions:
//! `PREDICTIONS.md` rows P15-P20, P22-P24, committed before the first run.
//!
//! # Results (2026-12-01)
//!
//! Counts in each test's doc comment and in `README.md` beside the fixture.

mod kernel_diff;

use std::collections::BTreeMap;

use kaki_bukit::comp_math::{self, CompMap};
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::decay::{decay_material, DecayChain, DecayData, UniformTaylor};
use kaki_bukit::material::Material;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::toolkit::commodity::Commodity;
use kaki_bukit::toolkit::position::Position;
use kaki_bukit::toolkit::symbolic::{PiecewiseFunction, PiecewisePiece, SymFunction};
use kernel_diff::{bits, compmap, int, recs, Agree, Stats};
use petir::linalg::Matrix;

/// P15-P17. `Position` latitude/longitude getters for 619 coordinate pairs
/// (19 hand-picked: poles, antimeridian, out-of-range; 600 uniform, every
/// tenth a near-duplicate of its predecessor) and `distance` both ways
/// between consecutive pairs. Out-of-range inputs: upstream warns and stores
/// a sentinel, the port returns an error (P17); those pairs are skipped and
/// counted. Results in README.
#[test]
fn p15_p17_position_matches_cyclus() {
    let mut get = Stats::default();
    let mut dist = Stats::default();
    let mut refused = 0;
    let rows = recs("POS");
    let mut ps: Vec<Option<Position>> = Vec::new();
    for f in &rows {
        match Position::new(bits(f[0]), bits(f[1])) {
            Ok(p) => {
                get.add(p.latitude(), bits(f[2]));
                get.add(p.longitude(), bits(f[3]));
                ps.push(Some(p));
            }
            Err(_) => {
                refused += 1;
                ps.push(None);
            }
        }
    }
    for f in recs("DIST") {
        let i = int(f[0]) as usize;
        match (&ps[i], &ps[i + 1]) {
            (Some(a), Some(b)) => {
                dist.add(a.distance(b), bits(f[1]));
                dist.add(b.distance(a), bits(f[2]));
            }
            _ => {}
        }
    }
    get.report("Position latitude/longitude");
    dist.report("Position distance");
    eprintln!("Position: {refused} out-of-range inputs refused by the port (upstream: sentinel)");
    assert_eq!(refused, 3);
    assert!(get.all_identical());
    // Not bit-identical: PETIR's sin/cos/atan2/powf (the musl-derived `libm`
    // crate and PETIR's own pow) differ from glibc by 1 ulp in 0.1-16 % of
    // arguments, and glibc is the correctly rounded side (`libm_attribution`
    // and README). Accepted under the root CLAUDE.md round-off allowance
    // (< 1e-9 relative, cause understood) and flagged for the maintainer.
    assert!(dist.worst_rel < 1e-9, "distance beyond round-off: {:e}", dist.worst_rel);
    assert!(dist.worst_ulp <= 3, "distance beyond the libm ulps: {}", dist.worst_ulp);
}

fn xs() -> Vec<f64> {
    let f = &recs("SX")[0];
    let n = int(f[0]) as usize;
    (0..n).map(|i| bits(f[1 + i])).collect()
}

/// P18-P19. `SymFunction` linear (60 functions) and exponential (60) at 58
/// abscissae (zeros, +-1, 1e-300, 1e300, 700, -745, random), and 40
/// piecewise functions of 1-5 linear/exponential pieces built through
/// upstream's `PiecewiseFunctionFactory::AddFunction` (half of them
/// `continuous`, where upstream sets `yoffset = f_so_far(x0) - g(0)`; the
/// port has no factory, so the test forms the same offset from the port's
/// own `value` calls). Results in README.
#[test]
fn p18_p19_symbolic_matches_cyclus() {
    let xs = xs();
    let mut lin = Stats::default();
    let mut expo = Stats::default();
    let mut pw = Stats::default();
    for f in recs("SLIN") {
        let g = SymFunction::linear(bits(f[1]), bits(f[2]));
        for (k, x) in xs.iter().enumerate() {
            lin.add(g.value(*x), bits(f[3 + k]));
        }
    }
    for f in recs("SEXP") {
        let g = SymFunction::exponential(bits(f[1]), bits(f[2]), bits(f[3]));
        for (k, x) in xs.iter().enumerate() {
            expo.add(g.value(*x), bits(f[4 + k]));
        }
    }
    for f in recs("SPW") {
        let cont = f[1] == "1";
        let n = int(f[2]) as usize;
        let mut p = PiecewiseFunction::new();
        for k in 0..n {
            let kind = f[3 + 4 * k];
            let p1 = bits(f[4 + 4 * k]);
            let p2 = bits(f[5 + 4 * k]);
            let start = bits(f[6 + 4 * k]);
            let g = if kind == "0" {
                SymFunction::linear(p1, p2)
            } else {
                SymFunction::exponential(p2, p1 * 0.05, p1)
            };
            let y = if cont {
                SymFunction::Piecewise(p.clone()).value(start) - g.value(0.0)
            } else {
                0.0
            };
            p.push(PiecewisePiece::new(g, start, y));
        }
        let at = 3 + 4 * n + 1; // skip "|"
        let h = SymFunction::Piecewise(p);
        for (k, x) in xs.iter().enumerate() {
            pw.add(h.value(*x), bits(f[at + k]));
        }
    }
    lin.report("linear");
    expo.report("exponential");
    pw.report("piecewise");
    assert!(lin.all_identical());
    // One value of 3480 differs by 1 ulp: PETIR `exp` vs glibc `exp`
    // (`libm_attribution`: 4 of 4000 random arguments differ, glibc
    // correctly rounded). Accepted under the round-off allowance, flagged.
    assert!(expo.worst_ulp <= 1, "exponential beyond 1 ulp: {}", expo.worst_ulp);
    assert!(pw.all_identical(), "piecewise not bit-identical");
    // Upstream refuses a piece that does not start after the last one; the
    // port's push sorts instead (no factory ported). Recorded.
    assert_eq!(recs("SPWERR")[0][0], "1");
}

fn unhex(s: &str) -> String {
    let h = &s[1..];
    let bytes: Vec<u8> = (0..h.len() / 2)
        .map(|i| match u8::from_str_radix(&h[2 * i..2 * i + 2], 16) {
            Ok(b) => b,
            Err(e) => panic!("bad hex in COM record: {e}"),
        })
        .collect();
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => panic!("COM record is not UTF-8: {e}"),
    }
}

/// P20. `Commodity` ordering and equality against `CommodityCompare` and
/// `Commodity::operator==` on every ordered pair of 63 names (empty, case,
/// spaces, multi-byte UTF-8, random printable ASCII): 3969 pairs.
#[test]
fn p20_commodity_order_matches_cyclus() {
    let rows = recs("COM");
    let names: Vec<String> = rows.iter().map(|f| unhex(f[1])).collect();
    let mut g = Agree::default();
    for (i, f) in rows.iter().enumerate() {
        let want: Vec<char> = f[2].chars().collect();
        for (j, w) in want.iter().enumerate() {
            let a = Commodity::new(&names[i]);
            let b = Commodity::new(&names[j]);
            let got = if a < b {
                if a == b { '?' } else { '<' }
            } else if a == b {
                '='
            } else {
                '>'
            };
            g.add(got == *w);
        }
    }
    g.report("Commodity ordering");
    assert_eq!(g.n, 63 * 63);
    assert_eq!(g.same, g.n);
}

/// pyne decay data exported by the harness, as a port `DecayChain`, and
/// the atomic masses of every nuclide in it.
fn pyne_chain(cram: bool) -> (DecayChain, AtomicMasses, BTreeMap<i32, (f64, f64)>) {
    let mut branches: BTreeMap<i32, Vec<(Nuc, f64)>> = BTreeMap::new();
    for f in recs("BR") {
        branches
            .entry(int(f[0]) as i32)
            .or_default()
            .push((Nuc(int(f[1]) as i32), bits(f[2])));
    }
    // cram.c's own matrix: column j holds -lambda_j on the diagonal and the
    // feeding rates branch(j -> i) * lambda_j below it.
    let mut cram_lambda: BTreeMap<i32, f64> = BTreeMap::new();
    let mut cram_feed: BTreeMap<i32, Vec<(i32, f64)>> = BTreeMap::new();
    for f in recs("CRAMM") {
        let i = int(f[0]) as i32;
        let j = int(f[1]) as i32;
        let v = bits(f[2]);
        if i == j {
            cram_lambda.insert(j, -v);
        } else {
            cram_feed.entry(j).or_default().push((i, v));
        }
    }
    let mut chain = DecayChain::new();
    let mut data = BTreeMap::new();
    for f in recs("DC") {
        let n = int(f[0]) as i32;
        let (lambda, br) = if cram {
            let l = match cram_lambda.get(&n) {
                Some(l) => *l,
                None => 0.0,
            };
            let feeds = match cram_feed.get(&n) {
                Some(v) => v.clone(),
                None => Vec::new(),
            };
            let br: Vec<(Nuc, f64)> = feeds.iter().map(|(i, v)| (Nuc(*i), *v / l)).collect();
            (l, br)
        } else {
            let br = match branches.get(&n) {
                Some(b) => b.clone(),
                None => Vec::new(),
            };
            (bits(f[1]), br)
        };
        data.insert(n, (lambda, bits(f[2])));
        if lambda > 0.0 {
            chain.insert(Nuc(n), DecayData::new(lambda, br));
        } else {
            chain.insert(Nuc(n), DecayData::stable());
        }
    }
    let mut pairs: Vec<(Nuc, f64)> = recs("DMASS")
        .iter()
        .map(|f| (Nuc(int(f[0]) as i32), bits(f[1])))
        .collect();
    for f in recs("MASS") {
        pairs.push((Nuc(int(f[0]) as i32), bits(f[1])));
    }
    // Daughters that appear only in cram.c's matrix get their pyne mass from
    // DMASS when the harness exported it; any other gets its mass number,
    // which affects only that nuclide's (trace) mass fraction.
    for feeds in cram_feed.values() {
        for (i, _) in feeds {
            if !pairs.iter().any(|(n, _)| n.0 == *i) {
                pairs.push((Nuc(*i), f64::from(Nuc(*i).a())));
            }
        }
    }
    (chain, AtomicMasses::from_pairs(&pairs), data)
}

/// P22. `DecayData::from_half_life(pyne::half_life(n))` against
/// `pyne::decay_const(n)` for the 89 of the 137 exported chain nuclides with
/// a finite half-life. Result in README.
#[test]
fn p22_decay_constant_matches_pyne() {
    let (_, _, data) = pyne_chain(false);
    let mut s = Stats::default();
    for (n, (lambda, hl)) in &data {
        if hl.is_finite() && *hl > 0.0 {
            match DecayData::from_half_life(*hl, Vec::new()) {
                Ok(d) => s.add(d.decay_constant, *lambda),
                Err(e) => panic!("from_half_life({hl}) for {n}: {e:?}"),
            }
        }
    }
    s.report("from_half_life vs pyne::decay_const");
    assert!(s.all_identical());
}

/// P23. `decay_material` against `Material::Decay(t)` on 60 untracked
/// materials (1-4 nuclides from mixed, slow-only and fast sets; `t` of 0,
/// 1, 12, 120 steps of `kDefaultTimeStepDur` = 2629850 s), pyne decay data
/// and masses.
///
/// Three explained differences, each measured separately:
/// 1. **Skip threshold.** Upstream decays only if some nuclide would
///    change by `>= 1e-4` (`eps_decay`, `material.cc`); otherwise the
///    material is untouched. The port always decays. On skipped cases the
///    port's normalised fractions differ by the (tiny) decay upstream
///    skipped.
/// 2. **Quantity.** Upstream `Transmute`s, keeping `qty_` fixed; the port
///    rebuilds the quantity from the decayed atoms (documented in
///    `decay_material`). The difference is the physical mass change.
/// 3. **Solver.** CRAM14 (pyne) vs CRAM48 (PETIR): normalised mass
///    fractions on decayed cases agree to the CRAM14 error, compared
///    absolutely (fraction units) because trace daughters have large
///    relative error in CRAM14 (gh:#1431, C3c).
/// 4. **Decay data.** Upstream's live path does not read
///    `pyne::decay_const`; `Composition::NewDecay` uses the matrix compiled
///    into `cram.c`, whose decay constants differ from `cyclus_nuc_data.h5`
///    for 9 of the 137 chain nuclides (Pu-241 by -0.27 %, Tl-209 +1.8 %,
///    Pb-209, Pb-214, Ac-225, Th-227, Bi-209, Eu-151, and Pm-148m, whose
///    `pyne::decay_const` is NaN while cram.c has 0). The test runs
///    the port twice, with the nuc_data constants and with `cram.c`'s
///    diagonal (exported by the harness), and asserts agreement only for the
///    second, where the port's chain is built from `cram.c`'s whole matrix
///    (diagonal and feeding rates, exported by the harness).
#[test]
fn p23_decay_material_vs_cyclus() {
    let (chain, masses, _) = pyne_chain(false);
    let (cram_chain, _, _) = pyne_chain(true);
    let step = bits_u64(recs("DSTEP")[0][0]);
    let mut skipped = 0;
    let mut decayed_cases = 0;
    let mut qty_rel_worst: f64 = 0.0;
    let mut frac_abs_worst: f64 = 0.0;
    let mut cram_frac_abs_worst: f64 = 0.0;
    let mut skip_frac_abs_worst: f64 = 0.0;
    for f in recs("DMAT") {
        let t = int(f[1]);
        let q = bits(f[2]);
        let (v, next) = compmap(&f, 3);
        let up_decayed = f[next + 1] == "1";
        let up_qty = bits(f[next + 2]);
        let (up_mass, _) = compmap(&f, next + 4);
        assert_eq!(up_qty.to_bits(), q.to_bits(), "upstream keeps the quantity");
        let mut uf = up_mass.clone();
        comp_math::normalize(&mut uf, 1.0);
        let mut worst = [0.0_f64; 2];
        let mut port_qty = 0.0;
        for (w, ch) in [&chain, &cram_chain].iter().enumerate() {
            let c = match Composition::from_mass(v.clone(), &masses) {
                Ok(c) => c,
                Err(e) => panic!("{e:?}"),
            };
            let mut m = match Material::with_unit_value(q, c, 1.0) {
                Ok(m) => m,
                Err(e) => panic!("{e:?}"),
            };
            match decay_material(&mut m, ch, t as f64 * step as f64, t, &masses) {
                Ok(()) => {}
                Err(e) => panic!("decay_material failed: {e:?}"),
            }
            if w == 0 {
                port_qty = m.quantity();
            }
            let mut pf = m.comp().mass().clone();
            comp_math::normalize(&mut pf, 1.0);
            worst[w] = max_abs_frac_diff(&pf, &uf);
        }
        if up_decayed {
            decayed_cases += 1;
            frac_abs_worst = frac_abs_worst.max(worst[0]);
            cram_frac_abs_worst = cram_frac_abs_worst.max(worst[1]);
            qty_rel_worst = qty_rel_worst.max(((port_qty - up_qty) / up_qty).abs());
        } else {
            skipped += 1;
            skip_frac_abs_worst = skip_frac_abs_worst.max(worst[0]);
        }
    }
    eprintln!(
        "decay_material: {decayed_cases} decayed upstream; worst |fraction diff| with nuc_data \
         decay constants {frac_abs_worst:e}, with cram.c's own {cram_frac_abs_worst:e}; worst quantity \
         rel diff (port rebuilds mass) {qty_rel_worst:e}; {skipped} skipped upstream (eps_decay), \
         worst |fraction diff| there {skip_frac_abs_worst:e}"
    );
    assert_eq!(decayed_cases + skipped, 60);
    assert!(
        cram_frac_abs_worst < 1e-12,
        "with cram.c's decay constants the fractions differ beyond CRAM14 error: {cram_frac_abs_worst:e}"
    );
    assert!(skip_frac_abs_worst < 1e-4, "a skipped case changed by more than eps_decay");
}

/// Largest absolute difference of two normalised maps over the union of
/// their keys (absent = 0).
fn max_abs_frac_diff(p: &CompMap, u: &CompMap) -> f64 {
    let mut worst: f64 = 0.0;
    for (k, x) in u {
        let y = match p.get(k) {
            Some(y) => *y,
            None => 0.0,
        };
        worst = worst.max((y - x).abs());
    }
    for (k, y) in p {
        if !u.contains_key(k) {
            worst = worst.max(y.abs());
        }
    }
    worst
}

fn bits_u64(s: &str) -> u64 {
    match s.parse::<u64>() {
        Ok(v) => v,
        Err(e) => panic!("bad DSTEP: {e}"),
    }
}

/// P24. `UniformTaylor::solve` (default tolerance 1e-3) against
/// `UniformTaylor::MatrixExpSolver` on 80 random lower-triangular decay
/// matrices (1-5 nuclides, `lambda` in `[1e-3, 1]`, random branchings, a
/// stable end point half the time) and `t` in `[0.1, 20]`. Upstream holds the
/// matrix, the series and `exp(-alpha t)` in `long double`; the port in
/// `f64`. Results in README.
#[test]
fn p24_uniform_taylor_vs_cyclus() {
    let mut s = Stats::default();
    for f in recs("TAY") {
        let t = bits(f[1]);
        let n = int(f[2]) as usize;
        let a: Vec<f64> = (0..n * n).map(|k| bits(f[3 + k])).collect();
        let x0: Vec<f64> = (0..n).map(|k| bits(f[3 + n * n + k])).collect();
        let at = 3 + n * n + n + 1;
        let m = match Matrix::from_row_major(n, n, a) {
            Ok(m) => m,
            Err(e) => panic!("{e:?}"),
        };
        match UniformTaylor::solve_default_tol(&m, &x0, t) {
            Ok(x) => {
                assert_ne!(f[at], "E");
                for (k, v) in x.iter().enumerate() {
                    s.add(*v, bits(f[at + k]));
                }
            }
            Err(e) => assert_eq!(f[at], "E", "port refused, upstream solved: {e:?}"),
        }
    }
    s.report("UniformTaylor::solve vs MatrixExpSolver");
    assert!(s.worst_rel < 1e-12, "Taylor beyond long-double round-off: {:e}", s.worst_rel);
}

#[test]
fn fixture_has_every_section() {
    for tag in ["POS", "DIST", "SX", "SLIN", "SEXP", "SPW", "COM", "DC", "BR", "DMAT", "TAY"] {
        assert!(!recs(tag).is_empty(), "{tag}");
    }
    let _ = CompMap::new();
}

/// Attribution of P16/P19 residuals. The libm calls the ported kernels
/// make, on 4000 random arguments each: PETIR's `sin`, `cos`, `atan2`
/// (the `libm` crate, a musl port), `powf(x, 2)` and `exp` (PETIR's own),
/// and `sqrt`, against the glibc the harness links. Counts in README.
#[test]
fn libm_attribution() {
    use petir::real::{atan2, cos, exp, powf, sin, Real};
    let mut s_sin = Stats::default();
    let mut s_cos = Stats::default();
    let mut s_atan2 = Stats::default();
    let mut s_pow = Stats::default();
    let mut s_sqrt = Stats::default();
    let mut s_exp = Stats::default();
    for f in recs("LIBM") {
        let x = bits(f[0]);
        s_sin.add(sin(x), bits(f[1]));
        s_cos.add(cos(x), bits(f[2]));
        let y = bits(f[3]);
        let z = bits(f[4]);
        s_atan2.add(atan2(y, z), bits(f[5]));
        s_pow.add(powf(x, 2.0), bits(f[6]));
        s_sqrt.add(<f64 as Real>::sqrt(y), bits(f[7]));
        s_exp.add(exp(bits(f[8])), bits(f[9]));
    }
    s_sin.report("libm sin (PETIR/libm crate vs glibc)");
    s_cos.report("libm cos");
    s_atan2.report("libm atan2");
    s_pow.report("libm pow(x, 2)");
    s_sqrt.report("libm sqrt");
    s_exp.report("libm exp");
    assert!(s_sqrt.all_identical(), "sqrt is correctly rounded on both sides");
    for s in [s_sin, s_cos, s_atan2, s_pow, s_exp] {
        assert!(s.worst_ulp <= 1, "a libm routine differs by more than 1 ulp");
    }
}
