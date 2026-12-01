// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, second pass: tracked-material decay
//! (`kaki_bukit::material_decay`) against `Material::{Decay, comp, Absorb,
//! ExtractQty}` with a `Context`, in libcyclus built at the pinned commit
//! (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! `harness_gaps.cc` (seed 20261202) runs 240 cases, 80 per decay mode
//! (`never`, `manual`, `lazy`), of 10 random operations on a pool of
//! materials (five in six tracked, created through `Material::Create` on a
//! context whose `time()` the harness sets): create, advance the clock,
//! `Decay(t)` with `t` drawn from `-1`, now, the future, before the last
//! decay, and in between; `comp()`; `Absorb`; `ExtractQty`. Compositions are
//! drawn from the 16 nuclides of the first pass's decay section (Sr-90 to
//! U-238). After every operation it prints the outcome (and, for `Decay` and
//! `comp()`, whether the composition object changed) and every material's
//! quantity, unit value, `prev_decay_time` and composition, read through the
//! private `comp_` so that printing does not itself trigger lazy decay.
//!
//! The port replays the same operations through `material_decay` with a
//! `DecayClock` in place of the context. Its threshold data are
//! `pyne::decay_const` (`TNUC` records); its solve chain is `cram.c`'s
//! compiled matrix (`CRAMM` records of the first-pass fixture), because
//! that, not pyne's data, is what `Composition::NewDecay` uses.
//!
//! Pass criterion: every outcome, every "composition changed" flag, every
//! quantity and unit value (bit for bit) and every `prev_decay_time`
//! agree; mass fractions agree within 1e-12 absolute, the CRAM14 (upstream)
//! vs CRAM48 (port) approximation and the decay-line cache (module docs of
//! `material_decay`), measured and reported.
//!
//! # Results (2026-12-01)
//!
//! Recorded in the README beside the fixture (row G8) and printed with
//! `--nocapture`.

mod kernel_diff;

use kaki_bukit::comp_math::{self, CompMap};
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::decay::{DecayChain, DecayData};
use kaki_bukit::material::Material;
use kaki_bukit::material_decay::{self as md, DecayClock, DecayLines, MaterialDecayData};
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::sim::DecayMode;
use kernel_diff::{bits, compmap, gaps, int, pyne_chain, Stats};

fn data() -> MaterialDecayData {
    let mut threshold = DecayChain::new();
    let mut pairs = Vec::new();
    for f in gaps("TNUC") {
        let n = Nuc(int(f[0]) as i32);
        let lambda = bits(f[1]);
        if lambda > 0.0 {
            threshold.insert(n, DecayData::new(lambda, Vec::new()));
        } else {
            threshold.insert(n, DecayData::stable());
        }
        pairs.push((n, bits(f[2])));
    }
    let (mut solve, _, _) = pyne_chain(true);
    // Nuclides the decays produce that the first-pass export has no column
    // for (Tl-205, stable): listed so the port does not drop them.
    for (n, _) in &pairs {
        if solve.get(*n).is_none() {
            solve.insert(*n, DecayData::stable());
        }
    }
    MaterialDecayData {
        threshold,
        solve,
        masses: AtomicMasses::from_pairs(&pairs),
    }
}

fn norm(m: &CompMap) -> CompMap {
    let mut v = m.clone();
    comp_math::normalize(&mut v, 1.0);
    v
}

/// Two distinct elements of a slice, mutably.
fn pair(pool: &mut [Material], i: usize, j: usize) -> (&mut Material, &mut Material) {
    if i < j {
        let (l, r) = pool.split_at_mut(j);
        (&mut l[i], &mut r[0])
    } else {
        let (l, r) = pool.split_at_mut(i);
        (&mut r[0], &mut l[j])
    }
}

/// G8. See the module docs.
#[test]
fn g8_tracked_decay_matches_cyclus() {
    let d = data();
    let dt = int(&gaps("TDT")[0][0]) as u64;
    let tops = gaps("TOP");
    let tms = gaps("TMS");
    let mut tms_at = 0;
    let mut outcomes = 0;
    let mut flags = 0;
    let mut decays = 0;
    let mut qty = Stats::default();
    let mut times = 0;
    let mut frac = Stats::default();
    let mut frac_abs: f64 = 0.0;
    let mut only_one = 0;
    let mut only_one_max: f64 = 0.0;
    let mut case = -1;
    let mut clock = DecayClock { mode: DecayMode::Never, time: 0, dt };
    let mut pool: Vec<Material> = Vec::new();
    let mut lines = DecayLines::new();
    let mut tracked: Vec<bool> = Vec::new();
    let cases = gaps("TCASE");
    assert_eq!(cases.len(), 240);
    for f in &tops {
        let cid = int(f[0]);
        if cid != case {
            case = cid;
            let c = match cases.iter().find(|c| int(c[0]) == cid) {
                Some(c) => c,
                None => panic!("no TCASE {cid}"),
            };
            let mode = match DecayMode::parse(c[1]) {
                Ok(m) => m,
                Err(e) => panic!("{e:?}"),
            };
            clock = DecayClock { mode, time: int(c[2]), dt };
            pool.clear();
            tracked.clear();
        }
        let op = int(f[2]);
        let bar = match f.iter().position(|x| *x == "|") {
            Some(p) => p,
            None => panic!("no | in TOP"),
        };
        let args = &f[3..bar];
        let out = &f[bar + 1..];
        let ck = |t: bool| if t { Some(clock) } else { None };
        let (port_ok, port_flag): (bool, Option<bool>) = match op {
            0 => {
                let tr = args[0] == "1";
                let (v, _) = compmap(args, 3);
                let c = match Composition::from_mass(v, &d.masses) {
                    Ok(c) => c,
                    Err(e) => panic!("{e:?}"),
                };
                let mut m = match Material::with_unit_value(bits(args[1]), c, bits(args[2])) {
                    Ok(m) => m,
                    Err(e) => panic!("{e:?}"),
                };
                if tr {
                    m.set_prev_decay_time(clock.time);
                }
                pool.push(m);
                tracked.push(tr);
                (true, None)
            }
            1 => {
                clock.time = int(args[0]);
                (true, None)
            }
            2 => {
                let i = int(args[0]) as usize;
                let c = ck(tracked[i]);
                let before = pool[i].comp().clone();
                match md::decay(&mut pool[i], int(args[1]), c.as_ref(), &d, &mut lines) {
                    Ok(stepped) => {
                        decays += usize::from(stepped);
                        (true, Some(!pool[i].comp().same_object(&before)))
                    }
                    Err(_) => (false, Some(!pool[i].comp().same_object(&before))),
                }
            }
            3 => {
                let i = int(args[0]) as usize;
                let c = ck(tracked[i]);
                let before = pool[i].comp().clone();
                match md::comp(&mut pool[i], c.as_ref(), &d, &mut lines) {
                    Ok(now) => (true, Some(!now.same_object(&before))),
                    Err(_) => (false, Some(!pool[i].comp().same_object(&before))),
                }
            }
            4 | 5 => {
                let i = int(args[0]) as usize;
                let j = int(args[1]) as usize;
                let (ci, cj) = (ck(tracked[i]), ck(tracked[j]));
                let (a, b) = pair(&mut pool, i, j);
                match md::absorb(a, b, ci.as_ref(), cj.as_ref(), &d, &mut lines) {
                    Ok(()) => (true, None),
                    Err(_) => (false, None),
                }
            }
            _ => {
                let i = int(args[0]) as usize;
                match pool[i].extract_qty(bits(args[1])) {
                    Ok(e) => {
                        pool.push(e);
                        tracked.push(tracked[i]);
                        (true, None)
                    }
                    Err(_) => (false, None),
                }
            }
        };
        let want_ok = out[0] == "OK";
        assert!(want_ok || out[0] == "E3", "unexpected outcome {out:?}");
        assert_eq!(port_ok, want_ok, "case {cid} step {} op {op}: outcome", f[1]);
        outcomes += 1;
        if let Some(pf) = port_flag {
            assert_eq!(pf, out[1] == "1", "case {cid} step {} op {op}: decayed flag", f[1]);
            flags += 1;
        }
        // The pool after this step.
        for (k, m) in pool.iter().enumerate() {
            let r = &tms[tms_at];
            tms_at += 1;
            assert_eq!((int(r[0]), int(r[1]), int(r[2]) as usize), (cid, int(f[1]), k));
            assert_eq!(r[3] == "1", tracked[k]);
            qty.add(m.quantity(), bits(r[4]));
            let uv = bits(r[5]);
            // Upstream's unit value is NaN after absorbing into an empty
            // material from an empty one (0/0); the port keeps the old one
            // (first-pass row P8).
            if !uv.is_nan() {
                qty.add(m.unit_value(), uv);
            }
            assert_eq!(m.prev_decay_time(), int(r[6]), "case {cid} step {} material {k}: prev_decay_time", f[1]);
            times += 1;
            let (want, _) = compmap(r, 7);
            let got = norm(m.comp().mass());
            let want = norm(&want);
            frac.add_map(&got, &want);
            for (n, w) in &want {
                let g = match got.get(n) {
                    Some(g) => *g,
                    None => {
                        only_one += 1;
                        only_one_max = only_one_max.max(*w);
                        0.0
                    }
                };
                frac_abs = frac_abs.max((g - w).abs());
            }
            for (n, g) in &got {
                if !want.contains_key(n) {
                    only_one += 1;
                    only_one_max = only_one_max.max(*g);
                    frac_abs = frac_abs.max(*g);
                }
            }
        }
    }
    assert_eq!(tms_at, tms.len());
    qty.report("tracked decay: quantity and unit value");
    frac.report("tracked decay: normalised mass fractions");
    eprintln!(
        "tracked decay: outcomes={outcomes} flags={flags} (decays={decays}) prev_decay_time={times} worst |fraction diff|={frac_abs:e} nuclides on one side only={only_one} (largest fraction {only_one_max:e})"
    );
    assert!(qty.all_identical());
    assert!(frac_abs < 1e-12, "fractions differ by {frac_abs:e}");
}
