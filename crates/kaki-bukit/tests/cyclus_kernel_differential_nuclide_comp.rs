// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, part 1: `nuclide`, `composition`, `comp_math`
//! against libcyclus built at the pinned commit (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! `verification_and_validation/cyclus_kernel_differential/harness.cc`
//! generates inputs (fixed-seed `mt19937_64`, plus hand-picked edge cases),
//! calls cyclus's own `pyne::nucname::*`, `pyne::atomic_mass`,
//! `Composition::CreateFromAtom/CreateFromMass` and `compmath::*`, and prints
//! inputs and outputs as exact bit patterns to `output/kernel.txt`. These
//! tests replay every input through the port and compare bit for bit.
//! Predictions (`PREDICTIONS.md`, rows P1-P6) were committed before the first
//! run. The pass criterion is bit-identity, except where a difference is
//! explained in the test's doc comment; there the test asserts that every
//! difference falls in the explained category, and nothing else.
//!
//! # Results (2026-12-01)
//!
//! The counts are in `README.md` beside the fixture, table "Results"; each
//! test's doc comment gives its own.

mod kernel_diff;

use kaki_bukit::comp_math::{self, CompMap};
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::nuclide::Nuc;
use kernel_diff::{bits, compmap, int, recs, Agree, Stats};

/// Atomic masses exported from `pyne::atomic_mass` by the harness.
fn pyne_masses() -> AtomicMasses {
    let pairs: Vec<(Nuc, f64)> = recs("MASS")
        .iter()
        .map(|f| (Nuc(int(f[0]) as i32), bits(f[1])))
        .collect();
    AtomicMasses::from_pairs(&pairs)
}

/// P1-P3. `Nuc::is_nuclide`, `z/a/m` and `Display` against
/// `pyne::nucname::{isnuclide, znum, anum, snum, name}` on 1142 ints
/// (42 hand-picked, 400 uniform over `0..2^31`, 400 random `zzzaaassss`, 300
/// uniform over `0..=10^7`).
///
/// Results: `is_nuclide` agrees on every int above `10_000_000` and every
/// negative; it disagrees only on ints in `1..=10_000_000`, where pyne's
/// `id()` first re-reads the int as zzaaam (`922350`), MCNP (`92235`,
/// `95242` -> Am-242m), cinder (`2350920`) or bare Z, which the port does
/// not do (the port takes id form only; see `Nuc::is_nuclide`). `z/a/m`
/// agree on every int pyne accepts in id form. `Display` agrees with
/// `name()` everywhere pyne has an element symbol; pyne's table lacks Z 113,
/// 115, 117, 118 and every Z > 118, where `name()` throws and the port prints
/// the IUPAC symbol or the raw id.
#[test]
fn p1_p3_nucname_matches_pyne() {
    let mut isnuc = Agree::default();
    let mut zam = Agree::default();
    let mut name = Agree::default();
    let mut isnuc_small_diff = 0;
    let mut name_unknown_symbol = 0;
    for f in recs("NUC") {
        let n = int(f[0]) as i32;
        let nuc = Nuc(n);
        let up = f[1] == "1";
        let same = nuc.is_nuclide() == up;
        isnuc.add(same);
        if !same {
            assert!(
                (1..=10_000_000).contains(&n),
                "is_nuclide({n}) differs outside the explained small-int range"
            );
            assert!(up, "only pyne's re-reading of small ints may say yes where the port says no ({n})");
            isnuc_small_diff += 1;
        }
        if f[2] != "E" && int(f[2]) == i64::from(n) {
            let ok = i64::from(nuc.z()) == int(f[3])
                && i64::from(nuc.a()) == int(f[4])
                && i64::from(nuc.m()) == int(f[5]);
            zam.add(ok);
            assert!(ok, "z/a/m of {n}");
            let shown = format!("{nuc}");
            if f[6] == "E" {
                // pyne has no symbol for this Z.
                assert!(
                    matches!(nuc.z(), 113 | 115 | 117 | 118) || nuc.z() > 118 || nuc.z() == 0,
                    "name({n}) threw upstream for a Z pyne should know"
                );
                name_unknown_symbol += 1;
            } else {
                let ok = shown == f[6];
                name.add(ok);
                assert!(ok, "Display {shown} vs pyne name {} for {n}", f[6]);
            }
        }
    }
    isnuc.report("is_nuclide vs isnuclide");
    zam.report("z/a/m vs znum/anum/snum (id-form ints)");
    name.report("Display vs name (pyne has a symbol)");
    eprintln!("is_nuclide differs on {isnuc_small_diff} small non-id-form ints; name() threw on {name_unknown_symbol}");
    assert_eq!(isnuc.n, 1142);
}

/// P4-P5. `Composition::from_atom/from_mass` with pyne's atomic masses
/// against `CreateFromAtom(v)->mass()` and `CreateFromMass(v)->atom()`,
/// 400 random maps (1-8 nuclides of a 34-nuclide pool, values in
/// `[0, 1)`, `[1e-15, 1e-9]`, `[1e3, 1e9]` and exact zeros).
/// Result: bit-identical on every value. `AtomicMasses::MassNumber` against
/// the same pyne masses is recorded, not asserted (mass defect).
#[test]
fn p4_p5_composition_matches_cyclus() {
    let masses = pyne_masses();
    let mut a2m = Stats::default();
    let mut m2a = Stats::default();
    let ins = recs("CIN");
    let outs_a2m = recs("CA2M");
    let outs_m2a = recs("CM2A");
    assert_eq!(ins.len(), 400);
    for k in 0..ins.len() {
        let (v, _) = compmap(&ins[k], 1);
        let (want_m, _) = compmap(&outs_a2m[k], 1);
        let (want_a, _) = compmap(&outs_m2a[k], 1);
        match Composition::from_atom(v.clone(), &masses) {
            Ok(c) => a2m.add_map(c.mass(), &want_m),
            Err(e) => panic!("from_atom refused an input cyclus accepted: {e:?}"),
        }
        match Composition::from_mass(v, &masses) {
            Ok(c) => m2a.add_map(c.atom(), &want_a),
            Err(e) => panic!("from_mass refused an input cyclus accepted: {e:?}"),
        }
    }
    a2m.report("from_atom -> mass");
    m2a.report("from_mass -> atom");
    assert!(a2m.all_identical() && m2a.all_identical());

    // P5, recorded only.
    let mut mn = Stats::default();
    for f in recs("MASS") {
        let nuc = Nuc(int(f[0]) as i32);
        match AtomicMasses::MassNumber.mass_of(nuc) {
            Ok(a) => mn.add(a, bits(f[1])),
            Err(e) => panic!("MassNumber has no mass for {nuc:?}: {e:?}"),
        }
    }
    mn.report("AtomicMasses::MassNumber vs pyne::atomic_mass (recorded, mass defect)");
}

/// P4, failure outcomes of the factories. Agree on invalid ids, a negative
/// quantity, `-0.0` (accepted by both) and the empty map. **Differ** on a
/// zzaaam key (`922350`): cyclus's `ValidNucs` accepts it through pyne's
/// `id()` re-reading, the port refuses it (consequence of P1).
#[test]
fn p4_composition_failure_outcomes() {
    let masses = pyne_masses();
    let mut agree = Agree::default();
    for f in recs("CERR") {
        let (v, _) = compmap(&f, 3);
        let up_atom_err = f[1] == "1";
        let up_mass_err = f[2] == "1";
        let pa = match Composition::from_atom(v.clone(), &AtomicMasses::MassNumber) {
            Ok(_) => false,
            Err(_) => true,
        };
        let pm = match Composition::from_mass(v.clone(), &masses) {
            Ok(_) => false,
            Err(_) => true,
        };
        let zzaaam_key = v.keys().any(|k| k.0 == 922350);
        for (p, u) in [(pa, up_atom_err), (pm, up_mass_err)] {
            agree.add(p == u);
            if p != u {
                assert!(zzaaam_key && p && !u, "unexplained factory outcome difference on {v:?}");
            }
        }
    }
    for f in recs("CNUC") {
        let n = int(f[0]) as i32;
        let up_err = f[1] == "1";
        let p = match Composition::from_nuclide(Nuc(n), &AtomicMasses::MassNumber) {
            Ok(_) => false,
            Err(_) => true,
        };
        agree.add(p == up_err);
        if p != up_err {
            assert!(n == 922350 && p, "unexplained from_nuclide difference on {n}");
        }
    }
    agree.report("composition factory outcomes");
}

/// P6. `comp_math` on 600 random map pairs (zeros, tiny, huge; every
/// seventh `b` negated; the last ten `a` carry a NaN): `add`, `sub`, `sum`,
/// `normalize` (to 1 or a random value), `apply_threshold` (0, negative,
/// random), `valid_nucs`, `all_positive`, `almost_eq` at six thresholds
/// against a perturbed copy and against `b`.
///
/// Results: every finite value bit-identical; every boolean and every error
/// outcome identical, including on the NaN cases. See README for counts.
#[test]
fn p6_comp_math_matches_cyclus() {
    let a_recs = recs("CMA");
    let b_recs = recs("CMB");
    let add = recs("ADD");
    let sub = recs("SUB");
    let sum = recs("SUM");
    let norm = recs("NORM");
    let thr = recs("THR");
    let flags = recs("FLAGS");
    let cmp = recs("CMP");
    let aeq = recs("AEQ");
    let mut s_add = Stats::default();
    let mut s_sub = Stats::default();
    let mut s_sum = Stats::default();
    let mut s_norm = Stats::default();
    let mut s_thr = Stats::default();
    let mut g_thr = Agree::default();
    let mut g_valid = Agree::default();
    let mut g_pos = Agree::default();
    let mut g_aeq = Agree::default();
    assert_eq!(a_recs.len(), 600);
    for c in 0..a_recs.len() {
        let (a, _) = compmap(&a_recs[c], 1);
        let (b, _) = compmap(&b_recs[c], 1);
        s_add.add_map(&comp_math::add(&a, &b), &compmap(&add[c], 1).0);
        s_sub.add_map(&comp_math::sub(&a, &b), &compmap(&sub[c], 1).0);
        s_sum.add(comp_math::sum(&a), bits(sum[c][1]));
        let val = bits(norm[c][1]);
        let mut n = a.clone();
        comp_math::normalize(&mut n, val);
        s_norm.add_map(&n, &compmap(&norm[c], 2).0);
        let th = bits(thr[c][1]);
        let mut t = a.clone();
        match comp_math::apply_threshold(&mut t, th) {
            Ok(()) => {
                g_thr.add(thr[c][2] != "E");
                if thr[c][2] != "E" {
                    s_thr.add_map(&t, &compmap(&thr[c], 2).0);
                }
            }
            Err(_) => g_thr.add(thr[c][2] == "E"),
        }
        g_valid.add(comp_math::valid_nucs(&a) == (flags[c][1] == "1"));
        g_pos.add(comp_math::all_positive(&a) == (flags[c][2] == "1"));
        g_pos.add(comp_math::all_positive(&b) == (flags[c][3] == "1"));
        let (p, _) = compmap(&cmp[c], 1);
        for k in 0..6 {
            let row = &aeq[c * 6 + k];
            let th = bits(row[1]);
            let got = match (comp_math::almost_eq(&a, &p, th), comp_math::almost_eq(&a, &b, th)) {
                (Ok(x), Ok(y)) => format!("{}{}", u8::from(x), u8::from(y)),
                (Err(_), Err(_)) => "E".to_string(),
                (Ok(_), Err(_)) | (Err(_), Ok(_)) => "mixed".to_string(),
            };
            g_aeq.add(got == row[2]);
        }
    }
    for f in recs("VALID") {
        let mut m = CompMap::new();
        m.insert(Nuc(int(f[0]) as i32), 1.0);
        let same = comp_math::valid_nucs(&m) == (f[1] == "1");
        g_valid.add(same);
        if !same {
            assert!(int(f[0]) <= 10_000_000, "valid_nucs differs on id-form key {}", f[0]);
        }
    }
    s_add.report("add");
    s_sub.report("sub");
    s_sum.report("sum (KahanSum)");
    s_norm.report("normalize");
    s_thr.report("apply_threshold values");
    g_thr.report("apply_threshold outcome");
    g_valid.report("valid_nucs");
    g_pos.report("all_positive");
    g_aeq.report("almost_eq");
    for s in [s_add, s_sub, s_sum, s_norm, s_thr] {
        assert!(s.all_identical());
    }
    assert_eq!(g_thr.same, g_thr.n);
    assert_eq!(g_pos.same, g_pos.n);
    assert_eq!(g_aeq.same, g_aeq.n);
    assert_eq!(g_valid.same + 3, g_valid.n, "only the three non-id-form VALID keys may differ");
}
