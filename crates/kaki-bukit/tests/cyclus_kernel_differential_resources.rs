// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, part 2: `material`, `product`, `toolkit::res_buf`,
//! `toolkit::total_inv_tracker`, `toolkit::mat_query` against libcyclus
//! built at the pinned commit (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! As part 1 (`cyclus_kernel_differential_nuclide_comp.rs`): the harness
//! drives cyclus's own `Material` / `Product` (untracked, `CreateUntracked`,
//! no `Context`), `toolkit::ResBuf<Material>`, `toolkit::TotalInvTracker`
//! and `toolkit::MatQuery` through random operation sequences
//! (fixed-seed `mt19937_64`), printing every input and the full state after
//! every operation as bit patterns; the tests replay the sequences through
//! the port. Atomic masses are pyne's, exported by the harness. Predictions:
//! `PREDICTIONS.md` rows P7-P14, P21, committed before the first run.
//!
//! **Composition identity.** Upstream compares `Composition::Ptr` by
//! address (`if (comp_ != c)` in `ExtractComp` and `Absorb`); the port
//! compares compositions by value. The random sequences draw every
//! composition from a pool of distinct values, so "same object" and "same
//! value" coincide and the comparison is meaningful; the one place they do
//! not (two upstream objects with equal values) is measured separately in
//! [`p7_equal_but_distinct_compositions`].
//!
//! # Results (2026-12-01)
//!
//! Counts in each test's doc comment and in `README.md` beside the fixture.

mod kernel_diff;

use kaki_bukit::comp_math::{self, CompMap};
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::material::{Material, DEFAULT_THRESHOLD};
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::product::Product;
use kaki_bukit::resource::Resource;
use kaki_bukit::toolkit::mat_query;
use kaki_bukit::toolkit::res_buf::{squash_all, ResBuf};
use kaki_bukit::toolkit::total_inv_tracker::TotalInvTracker;
use kernel_diff::{bits, compmap, int, recs, Agree, Stats};

fn pyne_masses() -> AtomicMasses {
    let pairs: Vec<(Nuc, f64)> = recs("MASS")
        .iter()
        .map(|f| (Nuc(int(f[0]) as i32), bits(f[1])))
        .collect();
    AtomicMasses::from_pairs(&pairs)
}

fn from_mass(v: CompMap, masses: &AtomicMasses) -> Composition {
    match Composition::from_mass(v, masses) {
        Ok(c) => c,
        Err(e) => panic!("harness composition refused by the port: {e:?}"),
    }
}

fn pool(tag: &str, masses: &AtomicMasses) -> Vec<Composition> {
    recs(tag)
        .iter()
        .map(|f| from_mass(compmap(f, 1).0, masses))
        .collect()
}

fn material(q: f64, c: Composition, uv: f64) -> Material {
    match Material::with_unit_value(q, c, uv) {
        Ok(m) => m,
        Err(e) => panic!("harness material refused by the port: {e:?}"),
    }
}

/// Compares one `MST` record (`qty uv mass | atom`) with a port material.
fn cmp_material(f: &[&str], m: &Material, s: &mut Stats) {
    s.add(m.quantity(), bits(f[2]));
    s.add(m.unit_value(), bits(f[3]));
    let (mass, next) = compmap(f, 4);
    s.add_map(m.comp().mass(), &mass);
    let (atom, _) = compmap(f, next + 1);
    s.add_map(m.comp().atom(), &atom);
}

/// P7. 60 random sequences of 25 operations (`ExtractQty`, `ExtractComp` at
/// the default threshold, `Absorb`, `Transmute`) over 2-4 starting
/// materials drawn from a 12-composition pool; after every operation the
/// quantity, unit value and both bases of the composition of every live
/// material are compared.
///
/// Results: every operation outcome agrees (including the refused
/// over-extractions) and every compared value is bit-identical — after the
/// default threshold was corrected (`DEFAULT_THRESHOLD`, 1e-14 -> upstream's
/// `eps_rsrc()` = 1e-6; see `README.md`).
#[test]
fn p7_material_sequences_match_cyclus() {
    let masses = pyne_masses();
    let pool = pool("MPOOL", &masses);
    let news = recs("MNEW");
    let ops = recs("MOP");
    let states = recs("MST");
    let mut s = Stats::default();
    let mut outcomes = Agree::default();
    let mut ni = 0;
    let mut si = 0;
    // Operations whose two compositions are equal in value. In these
    // sequences equal value <=> same upstream object (pool entries are
    // distinct values; an extracted piece shares its source's object), so
    // these are the identical-object cases of upstream's `comp_ != c` test.
    let mut same_xc = 0;
    let mut same_ab = 0;
    // Replay sequence by sequence.
    let mut seqs: Vec<i64> = ops.iter().map(|o| int(o[0])).collect();
    seqs.dedup();
    let mut oi = 0;
    for seq in seqs {
        let mut ms: Vec<Material> = Vec::new();
        while ni < news.len() && int(news[ni][0]) == seq {
            let f = &news[ni];
            ms.push(material(bits(f[2]), pool[int(f[1]) as usize].clone(), bits(f[3])));
            ni += 1;
        }
        while oi < ops.len() && int(ops[oi][0]) == seq {
            let f = &ops[oi];
            let i = int(f[3]) as usize;
            let up_ok = f[f.len() - 1] == "OK";
            let port_ok = match f[2] {
                "XQ" => match ms[i].extract_qty(bits(f[4])) {
                    Ok(x) => {
                        ms.push(x);
                        true
                    }
                    Err(_) => false,
                },
                "XC" => {
                    let c = &pool[int(f[4]) as usize];
                    if ms[i].comp() == c {
                        same_xc += 1;
                    }
                    match ms[i].extract_comp(bits(f[5]), c, DEFAULT_THRESHOLD, &masses) {
                        Ok(x) => {
                            ms.push(x);
                            true
                        }
                        Err(_) => false,
                    }
                }
                "AB" => {
                    let j = int(f[4]) as usize;
                    let other = ms[j].clone();
                    if ms[i].comp() == other.comp() {
                        same_ab += 1;
                    }
                    match ms[i].absorb(other, &masses) {
                        Ok(()) => {
                            ms.remove(j);
                            true
                        }
                        Err(_) => false,
                    }
                }
                "TR" => {
                    ms[i].transmute(pool[int(f[4]) as usize].clone(), 0);
                    true
                }
                other => panic!("unknown material op {other}"),
            };
            outcomes.add(port_ok == up_ok);
            assert_eq!(port_ok, up_ok, "outcome of {f:?}");
            let st = seq * 100 + int(f[1]);
            let mut count = 0;
            while si < states.len() && int(states[si][0]) == st {
                let idx = int(states[si][1]) as usize;
                cmp_material(&states[si], &ms[idx], &mut s);
                si += 1;
                count += 1;
            }
            assert_eq!(count, ms.len(), "live material count after {f:?}");
            oi += 1;
        }
    }
    outcomes.report("material op outcomes");
    s.report("material state after each op");
    eprintln!("material sequences: {same_xc} ExtractComp and {same_ab} Absorb with the same composition object");
    assert_eq!(outcomes.n, 1500);
    assert!(s.all_identical(), "material sequences not bit-identical");
}

/// Normalised mass fractions, through the port's `comp_math::normalize`
/// (bit-identical to upstream's `compmath::Normalize`, part 1).
fn fractions(v: &CompMap) -> CompMap {
    let mut n = v.clone();
    comp_math::normalize(&mut n, 1.0);
    n
}

/// P7, the identity divergence. 100 cases: `ExtractComp(x, c2)` from a
/// material of composition `c1`, and `Absorb` of a `c2` material into a `c1`
/// material, where `c1` and `c2` are separate upstream objects built from
/// the same map. Upstream (pointer comparison) runs the normalise / subtract
/// / add arithmetic and builds a new, rescaled composition; the port (value
/// comparison) keeps the composition. Raw maps then differ in scale by
/// construction, so the meaningful comparison is the normalised mass
/// fraction; quantities are compared raw.
///
/// Result: quantities bit-identical; normalised fractions agree to the
/// worst relative difference recorded in the README (round-off of the
/// arithmetic upstream performs and the port skips). Not a port defect: the
/// port's answer is the exact one, and upstream's result depends on whether
/// the caller happened to pass the same object.
#[test]
fn p7_equal_but_distinct_compositions() {
    let masses = pyne_masses();
    let ins = recs("MDUP");
    let xs = recs("MDUPX");
    let abs = recs("MDUPA");
    let mut qty = Stats::default();
    let mut frac = Stats::default();
    let mut frac_thr = Stats::default();
    let mut dropped = 0;
    for c in 0..ins.len() {
        let q = bits(ins[c][1]);
        let x = bits(ins[c][2]);
        let (v, _) = compmap(&ins[c], 3);
        let c1 = from_mass(v.clone(), &masses);
        let c2 = from_mass(v, &masses);
        let mut m = material(q, c1.clone(), 1.0);
        match m.extract_comp(x, &c2, DEFAULT_THRESHOLD, &masses) {
            Ok(_) => {}
            Err(e) => panic!("extract_comp refused an equal-composition extraction: {e:?}"),
        }
        qty.add(m.quantity(), bits(xs[c][2]));
        let up = fractions(&compmap(&xs[c], 4).0);
        let port = fractions(m.comp().mass());
        let kg = m.nuclide_masses();
        let any_dropped = port.keys().any(|k| !up.contains_key(k));
        for (k, v) in &port {
            match up.get(k) {
                Some(u) if any_dropped => frac_thr.add(*v, *u),
                Some(u) => frac.add(*v, *u),
                None => {
                    // Upstream's ApplyThreshold removed it: its remainder
                    // mass is at or below eps_rsrc() = 1e-6 kg.
                    assert!(kg[k] <= 1e-6 * (1.0 + 1e-12), "dropped {k:?} holds {} kg", kg[k]);
                    dropped += 1;
                }
            }
        }
        assert!(up.keys().all(|k| port.contains_key(k)));
        let mut n = material(q, c1, 1.0);
        match n.absorb(material(x, c2, 1.0), &masses) {
            Ok(()) => {}
            Err(e) => panic!("absorb refused: {e:?}"),
        }
        qty.add(n.quantity(), bits(abs[c][2]));
        frac.add_map(&fractions(n.comp().mass()), &fractions(&compmap(&abs[c], 4).0));
    }
    qty.report("equal-but-distinct: quantities");
    frac.report("equal-but-distinct: normalised mass fractions");
    frac_thr.report("equal-but-distinct: fractions where upstream's threshold cleared a nuclide");
    eprintln!("equal-but-distinct: {dropped} nuclides cleared by upstream's threshold, kept by the port");
    // Clearing <= 1e-6 kg out of a remainder of >= ~0.5 kg renormalises the
    // rest by at most ~2e-6.
    assert!(frac_thr.worst_rel < 2e-6, "threshold-affected fractions: {:e}", frac_thr.worst_rel);
    assert!(qty.all_identical());
    assert!(frac.worst_rel < 1e-13, "fractions differ beyond round-off: {:e}", frac.worst_rel);
}

/// P8, P9 acceptance edges. Recorded divergences (port hardenings), each
/// asserted to be exactly what README describes:
/// default unit value (upstream NaN, `kUnsetUnitValue`; port 1.0);
/// negative extraction (upstream accepts and grows the source; port
/// refuses); absorbing two zero-quantity resources (upstream unit value
/// 0/0 = NaN; port keeps the receiver's).
#[test]
fn p8_p9_acceptance_divergences() {
    let masses = pyne_masses();
    let pool = pool("MPOOL", &masses);
    let mdef = bits(recs("MDEF")[0][0]);
    assert!(mdef.is_nan(), "upstream default unit value is NaN");
    let m = match Material::new(10.0, pool[0].clone()) {
        Ok(m) => m,
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(m.unit_value(), 1.0, "port default unit value (divergence)");
    let mneg = &recs("MNEG")[0];
    assert_eq!(mneg[0], "0", "upstream accepts a negative ExtractQty");
    assert_eq!(bits(mneg[1]), 11.0, "and grows the source by it");
    let mut m2 = m.clone();
    let refused = match m2.extract_qty(-1.0) {
        Ok(_) => false,
        Err(_) => true,
    };
    assert!(refused, "port refuses a negative extraction (divergence)");
    let mz = &recs("MZERO")[0];
    assert!(bits(mz[1]).is_nan(), "upstream zero-total absorb: unit value NaN");
    let mut z1 = material(0.0, pool[1].clone(), 3.0);
    match z1.absorb(material(0.0, pool[2].clone(), 5.0), &masses) {
        Ok(()) => {}
        Err(e) => panic!("{e:?}"),
    }
    assert_eq!(z1.unit_value(), 3.0, "port keeps the receiver's unit value (divergence)");

    assert!(bits(recs("PDEF")[0][0]).is_nan());
    let pneg = &recs("PNEG")[0];
    assert_eq!(pneg[0], "0");
    assert_eq!(bits(pneg[1]), 6.0);
    assert!(bits(recs("PZERO")[0][0]).is_nan());
}

/// P9. 40 random sequences of 20 `Extract` / `Absorb` operations on three
/// products of three qualities. Quantity, unit value and quality of every
/// live product after every operation.
///
/// Result: outcomes agree (quality mismatches refused by both) and every
/// value is bit-identical.
#[test]
fn p9_product_sequences_match_cyclus() {
    let quals = ["MWh", "SWU", "power"];
    let news = recs("PNEW");
    let ops = recs("POP");
    let states = recs("PST");
    let mut s = Stats::default();
    let mut outcomes = Agree::default();
    let (mut ni, mut oi, mut si) = (0, 0, 0);
    let mut seqs: Vec<i64> = ops.iter().map(|o| int(o[0])).collect();
    seqs.dedup();
    for seq in seqs {
        let mut ps: Vec<Product> = Vec::new();
        while ni < news.len() && int(news[ni][0]) == seq {
            let f = &news[ni];
            let mut p = match Product::new(bits(f[2]), quals[int(f[1]) as usize]) {
                Ok(p) => p,
                Err(e) => panic!("{e:?}"),
            };
            p.set_unit_value(bits(f[3]));
            ps.push(p);
            ni += 1;
        }
        while oi < ops.len() && int(ops[oi][0]) == seq {
            let f = &ops[oi];
            let i = int(f[3]) as usize;
            let up_ok = f[5] == "OK";
            let port_ok = match f[2] {
                "X" => match ps[i].extract_qty(bits(f[4])) {
                    Ok(x) => {
                        ps.push(x);
                        true
                    }
                    Err(_) => false,
                },
                "AB" => {
                    let j = int(f[4]) as usize;
                    let other = ps[j].clone();
                    match ps[i].absorb(other) {
                        Ok(()) => {
                            ps.remove(j);
                            true
                        }
                        Err(_) => false,
                    }
                }
                other => panic!("unknown product op {other}"),
            };
            outcomes.add(port_ok == up_ok);
            assert_eq!(port_ok, up_ok, "outcome of {f:?}");
            let st = seq * 100 + int(f[1]);
            while si < states.len() && int(states[si][0]) == st {
                let r = &states[si];
                let p = &ps[int(r[1]) as usize];
                s.add(p.quantity(), bits(r[2]));
                s.add(p.unit_value(), bits(r[3]));
                assert_eq!(p.quality(), r[4]);
                si += 1;
            }
            oi += 1;
        }
    }
    outcomes.report("product op outcomes");
    s.report("product state after each op");
    assert!(s.all_identical());
}

fn quants(rs: &[Resource]) -> Vec<f64> {
    rs.iter().map(Resource::quantity).collect()
}

/// P10-P11. 80 random `ResBuf<Material>` sequences of 30 operations (push,
/// push of a vector, `PopVector`, `Pop(qty, eps)` with its squash, `PopN`,
/// `Pop`, `PopBack`, capacity changes, including over-capacity pushes,
/// over-quantity and negative pops). After every operation: outcome, popped
/// quantities, squashed composition, count, quantity, capacity, space.
///
/// Results: see README. Known divergence, asserted to be the only one: a
/// negative `PopVector` quantity (upstream returns nothing, port errors);
/// such an operation leaves both buffers unchanged.
#[test]
fn p10_p11_res_buf_sequences_match_cyclus() {
    let masses = pyne_masses();
    let pool = pool("RPOOL", &masses);
    let caps = recs("RCAP0");
    let ins = recs("RIN");
    let outs = recs("ROUT");
    let states = recs("RST");
    let mut s = Stats::default();
    let mut outcomes = Agree::default();
    let mut negative_pop = 0;
    let mut k = 0;
    for cap in caps.iter() {
        let seq = int(cap[0]);
        let mut b = ResBuf::new();
        let ok = match b.set_capacity(bits(cap[1])) {
            Ok(()) => true,
            Err(_) => false,
        };
        assert_eq!(ok, cap[2] == "OK");
        while k < ins.len() && int(ins[k][0]) / 100 == seq {
            let f = &ins[k];
            let out = &outs[k];
            let up_ok = out[1] == "OK";
            let mut popped: Vec<f64> = Vec::new();
            let mut squashed: Option<Resource> = None;
            let mut negative = false;
            let port_ok = match f[1] {
                "PUSH" => {
                    let m = material(bits(f[3]), pool[int(f[2]) as usize].clone(), 1.0);
                    match b.push(Resource::from(m)) {
                        Ok(()) => true,
                        Err(_) => false,
                    }
                }
                "PUSHV" => {
                    let n = int(f[2]) as usize;
                    let rs: Vec<Resource> = (0..n)
                        .map(|i| {
                            let c = pool[int(f[3 + 2 * i]) as usize].clone();
                            Resource::from(material(bits(f[4 + 2 * i]), c, 1.0))
                        })
                        .collect();
                    match b.push_all(rs) {
                        Ok(()) => true,
                        Err(_) => false,
                    }
                }
                "POPQ" => {
                    let q = bits(f[2]);
                    negative = q < 0.0 || q.is_nan();
                    match b.pop_qty(q) {
                        Ok(rs) => {
                            popped = quants(&rs);
                            true
                        }
                        Err(_) => false,
                    }
                }
                "POPE" => match b.pop_qty_eps(bits(f[2]), bits(f[3])) {
                    Ok(rs) => match squash_all(rs, &masses) {
                        Ok(r) => {
                            squashed = Some(r);
                            true
                        }
                        Err(_) => false,
                    },
                    Err(_) => false,
                },
                "POPN" => match b.pop_n(int(f[2]) as usize) {
                    Ok(rs) => {
                        popped = quants(&rs);
                        true
                    }
                    Err(_) => false,
                },
                "POP" => match b.pop() {
                    Ok(r) => {
                        popped = vec![r.quantity()];
                        true
                    }
                    Err(_) => false,
                },
                "POPB" => match b.pop_back() {
                    Ok(r) => {
                        popped = vec![r.quantity()];
                        true
                    }
                    Err(_) => false,
                },
                "CAP" => match b.set_capacity(bits(f[2])) {
                    Ok(()) => true,
                    Err(_) => false,
                },
                other => panic!("unknown ResBuf op {other}"),
            };
            if port_ok != up_ok && negative && up_ok {
                // Upstream PopVector(q < 0 or NaN) runs no loop and returns
                // an empty vector; the port refuses. Neither buffer changes.
                // (The NaN arises after an infinite-quantity push into an
                // infinite-capacity buffer: inf - inf.)
                assert_eq!(out[2], "0", "upstream popped something on a negative quantity");
                negative_pop += 1;
            } else {
                outcomes.add(port_ok == up_ok);
                assert_eq!(port_ok, up_ok, "outcome of {f:?}");
                if up_ok {
                    match f[1] {
                        "POPQ" | "POPN" => {
                            assert_eq!(int(out[2]) as usize, popped.len(), "{f:?}");
                            for (i, q) in popped.iter().enumerate() {
                                s.add(*q, bits(out[3 + i]));
                            }
                        }
                        "POP" | "POPB" => s.add(popped[0], bits(out[2])),
                        "POPE" => match &squashed {
                            Some(Resource::Material(m)) => {
                                s.add(m.quantity(), bits(out[2]));
                                s.add_map(m.comp().mass(), &compmap(out, 3).0);
                            }
                            Some(Resource::Product(_)) | None => panic!("squash lost the material"),
                        },
                        _ => {}
                    }
                }
            }
            let st = &states[k];
            assert_eq!(int(st[1]) as usize, b.count(), "count after {f:?}");
            s.add(b.quantity(), bits(st[2]));
            s.add(b.capacity(), bits(st[3]));
            s.add(b.space(), bits(st[4]));
            k += 1;
        }
    }
    outcomes.report("ResBuf op outcomes");
    s.report("ResBuf values");
    eprintln!("ResBuf negative PopVector (explained divergence): {negative_pop}");
    assert_eq!(k, ins.len());
    assert!(s.all_identical(), "ResBuf not bit-identical");
    // NaN capacity: upstream accepts, port refuses (hardening).
    assert_eq!(recs("RNAN")[0][0], "0");
    let mut b = ResBuf::new();
    let refused = match b.set_capacity(f64::NAN) {
        Ok(()) => false,
        Err(_) => true,
    };
    assert!(refused);
}

/// P21. 200 `TotalInvTracker`s over 1-3 buffers (finite or infinite
/// capacity, 0-3 materials each) and a finite or `f64::MAX` limit:
/// `quantity`, `capacity`, `total_capacity_bufs`, `space`, `empty`,
/// `constrained_buf_space` per buffer, and `set_capacity` near the held
/// quantity. Result: every value and outcome bit-identical.
#[test]
fn p21_total_inv_tracker_matches_cyclus() {
    let masses = pyne_masses();
    let pool = pool("TPOOL", &masses);
    let ins = recs("TIN");
    let outs = recs("TOUT");
    let mut s = Stats::default();
    let mut g = Agree::default();
    for c in 0..ins.len() {
        let f = &ins[c];
        let mx = bits(f[1]);
        let nb = int(f[2]) as usize;
        let mut at = 3;
        let mut bufs: Vec<ResBuf> = Vec::new();
        for _ in 0..nb {
            let mut b = match ResBuf::with_capacity(bits(f[at])) {
                Ok(b) => b,
                Err(e) => panic!("{e:?}"),
            };
            let np = int(f[at + 1]) as usize;
            for j in 0..np {
                // The harness draws the pool index without printing it; the
                // tracker reads quantities only, so any pool entry will do.
                let m = material(bits(f[at + 2 + j]), pool[0].clone(), 1.0);
                match b.push(Resource::from(m)) {
                    Ok(()) => {}
                    Err(r) => panic!("{:?}", r.error()),
                }
            }
            at += 2 + np;
            bufs.push(b);
        }
        let refs: Vec<&ResBuf> = bufs.iter().collect();
        let mut t = match TotalInvTracker::with_max(mx) {
            Ok(t) => t,
            Err(e) => panic!("{e:?}"),
        };
        let o = &outs[c];
        let vals = [
            t.quantity(&refs),
            t.capacity(&refs),
            t.total_capacity_bufs(&refs),
            t.space(&refs),
        ];
        for (i, v) in vals.iter().enumerate() {
            match v {
                Ok(x) => s.add(*x, bits(o[2 + i])),
                Err(e) => panic!("{e:?}"),
            }
        }
        match t.is_empty(&refs) {
            Ok(e) => g.add(e == (o[6] == "1")),
            Err(e) => panic!("{e:?}"),
        }
        for (i, b) in bufs.iter().enumerate() {
            match t.constrained_buf_space(&refs, b) {
                Ok(x) => s.add(x, bits(o[7 + i])),
                Err(e) => panic!("{e:?}"),
            }
        }
        let ok = match t.set_capacity(bits(o[1]), &refs) {
            Ok(()) => true,
            Err(_) => false,
        };
        g.add(ok == (o[7 + nb] == "OK"));
        s.add(t.tracker_capacity(), bits(o[8 + nb]));
    }
    s.report("TotalInvTracker values");
    g.report("TotalInvTracker empty/set_capacity outcomes");
    assert!(s.all_identical());
    assert_eq!(g.same, g.n);
}

/// P12-P14. `MatQuery` on 300 random materials (pyne masses): `mass_frac`,
/// `atom_frac`, `mass`, `moles` for each of 34 pool nuclides (present or
/// absent), `mass_frac` / `atom_frac` of a random nuclide set, `Amount` of a
/// random or sub-composition, `AlmostEq` at three thresholds against a
/// perturbed copy. Results in README.
#[test]
fn p12_p14_mat_query_matches_cyclus() {
    let masses = pyne_masses();
    let pool_nucs: Vec<Nuc> = recs("MASS").iter().map(|f| Nuc(int(f[0]) as i32)).collect();
    let ins = recs("QIN");
    let outs = recs("QOUT");
    let sets = recs("QSET");
    let amts = recs("QAMT");
    let aeqs = recs("QAEQ");
    let mut s_mf = Stats::default();
    let mut s_af = Stats::default();
    let mut s_m = Stats::default();
    let mut s_mol = Stats::default();
    let mut s_set = Stats::default();
    let mut s_amt = Stats::default();
    let mut g = Agree::default();
    for c in 0..ins.len() {
        let q = bits(ins[c][1]);
        let (v, _) = compmap(&ins[c], 2);
        let m = material(q, from_mass(v, &masses), 1.0);
        for (i, nuc) in pool_nucs.iter().enumerate() {
            let o = &outs[c];
            s_mf.add(mat_query::mass_frac(&m, *nuc), bits(o[1 + 4 * i]));
            s_af.add(mat_query::atom_frac(&m, *nuc), bits(o[2 + 4 * i]));
            s_m.add(mat_query::mass(&m, *nuc), bits(o[3 + 4 * i]));
            match mat_query::moles(&m, *nuc, &masses) {
                Ok(x) => s_mol.add(x, bits(o[4 + 4 * i])),
                Err(e) => panic!("{e:?}"),
            }
        }
        let sf = &sets[c];
        let n = int(sf[3]) as usize;
        let set: Vec<Nuc> = (0..n).map(|k| Nuc(int(sf[4 + k]) as i32)).collect();
        s_set.add(mat_query::mass_frac_of(&m, &set), bits(sf[1]));
        s_set.add(mat_query::atom_frac_of(&m, &set), bits(sf[2]));
        let (w, _) = compmap(&amts[c], 2);
        s_amt.add(mat_query::amount(&m, &from_mass(w, &masses)), bits(amts[c][1]));
        let (p, _) = compmap(&aeqs[c], 2);
        let o = material(q, from_mass(p, &masses), 1.0);
        let mut r = String::new();
        for th in [1e-12, 1e-6, 1e-3] {
            match mat_query::almost_eq(&m, &o, th) {
                Ok(x) => r.push(if x { '1' } else { '0' }),
                Err(e) => panic!("{e:?}"),
            }
        }
        g.add(r == aeqs[c][1]);
    }
    s_mf.report("mass_frac");
    s_af.report("atom_frac");
    s_m.report("mass");
    s_mol.report("moles");
    s_set.report("mass_frac(set), atom_frac(set)");
    s_amt.report("Amount");
    g.report("AlmostEq");
    for s in [s_mf, s_af, s_m, s_mol, s_set, s_amt] {
        assert!(s.all_identical());
    }
    assert_eq!(g.same, g.n);
}

/// P7, the identical-object counterpart of
/// [`p7_equal_but_distinct_compositions`]: 100 cases where `ExtractComp(x,
/// c1)` and `Absorb` are given the material's **own** composition object, so
/// upstream's `comp_ != c` short-circuits exactly as the port's value
/// comparison does. Compared raw (no normalisation): remainder, extracted
/// material and absorbed material, quantity, unit value and both bases.
///
/// Result: bit-identical on every value (README row P7).
#[test]
fn p7_same_object_compositions() {
    let masses = pyne_masses();
    let ins = recs("MSAME");
    let xs = recs("MSAMEX");
    let xe = recs("MSAMEXE");
    let ab = recs("MSAMEA");
    let mut s = Stats::default();
    assert_eq!(ins.len(), 100);
    for c in 0..ins.len() {
        let q = bits(ins[c][1]);
        let x = bits(ins[c][2]);
        let (v, _) = compmap(&ins[c], 3);
        let c1 = from_mass(v, &masses);
        let mut m = material(q, c1.clone(), 1.0);
        let e = match m.extract_comp(x, &c1, DEFAULT_THRESHOLD, &masses) {
            Ok(e) => e,
            Err(err) => panic!("extract_comp refused a same-object extraction: {err:?}"),
        };
        cmp_material(&xs[c], &m, &mut s);
        cmp_material(&xe[c], &e, &mut s);
        let mut n = material(q, c1.clone(), 1.0);
        match n.absorb(material(x, c1, 1.0), &masses) {
            Ok(()) => {}
            Err(err) => panic!("absorb refused: {err:?}"),
        }
        cmp_material(&ab[c], &n, &mut s);
    }
    s.report("same-object compositions: remainder, extracted, absorbed");
    assert!(s.all_identical());
}
