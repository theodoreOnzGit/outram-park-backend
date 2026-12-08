// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Kernel differential, second pass: `Position::to_iso6709`,
//! `res_buf::squash_all` and `CommodityRecipeContext` against libcyclus built
//! at the pinned commit (cyclus `d4faab7`).
//!
//! # Methodology
//!
//! `verification_and_validation/cyclus_kernel_differential/harness_gaps.cc`
//! (seed 20261202) calls `toolkit::Position::ToString` in all three formats,
//! `toolkit::Squash` (Material and Resource/Product overloads) and
//! `toolkit::CommodityRecipeContext`, printing inputs and outputs (doubles as
//! bit patterns, strings hex-encoded) to `output/gaps.txt`. These tests
//! replay every input and compare: strings byte for byte, doubles bit for
//! bit, outcomes (value or exception) exactly. Predictions: rows G5-G7 of
//! `PREDICTIONS.md`, committed before the run.
//!
//! # Results (2026-12-01)
//!
//! Recorded in the README beside the fixture (rows G5-G7); each test's doc
//! comment gives its counts.

mod kernel_diff;

use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::{AtomicMasses, Composition};
use kaki_bukit::material::Material;
use kaki_bukit::nuclide::Nuc;
use kaki_bukit::product::Product;
use kaki_bukit::resource::Resource;
use kaki_bukit::toolkit::commodity_recipe_context::CommodityRecipeContext;
use kaki_bukit::toolkit::position::{Position, StringFormat};
use kaki_bukit::toolkit::res_buf::squash_all;
use kernel_diff::{bits, compmap, gaps, hexstr, int, Stats};

/// G5. `Position::to_iso6709` vs `Position::ToString` on 1520 positions,
/// three formats each (4560 strings), plus the getters and the default
/// argument. 2026-12-01: all 4560 strings identical, getters bit-identical.
#[test]
fn g5_position_to_string_matches_cyclus() {
    let recs = gaps("POS");
    assert_eq!(recs.len(), 1520);
    let mut getters = Stats::default();
    let mut same = 0;
    let mut bad = Vec::new();
    for f in &recs {
        let p = match Position::new(bits(f[0]), bits(f[1])) {
            Ok(p) => p,
            Err(e) => panic!("in-range position refused: {e:?}"),
        };
        getters.add(p.latitude(), bits(f[2]));
        getters.add(p.longitude(), bits(f[3]));
        for (k, fmt) in [
            StringFormat::Degrees,
            StringFormat::DegreesMinutes,
            StringFormat::DegreesMinutesSeconds,
        ]
        .into_iter()
        .enumerate()
        {
            let want = hexstr(f[4 + k]);
            let got = p.to_iso6709(fmt);
            if got == want {
                same += 1;
            } else if bad.len() < 30 {
                bad.push(format!("({}, {}) {fmt:?}: port {got} cyclus {want}", bits(f[0]), bits(f[1])));
            }
        }
    }
    let def = gaps("POSDEF");
    let p = match Position::new(12.5, -7.25) {
        Ok(p) => p,
        Err(e) => panic!("{e:?}"),
    };
    assert_eq!(p.to_iso6709(StringFormat::default()), hexstr(def[0][0]));
    getters.report("Position getters (gaps inputs)");
    eprintln!("Position::to_iso6709: n={} identical={same}", 3 * recs.len());
    assert!(getters.all_identical());
    assert!(bad.is_empty(), "{bad:#?}");
}

fn masses() -> AtomicMasses {
    let pairs: Vec<(Nuc, f64)> = gaps("MASS")
        .iter()
        .map(|f| (Nuc(int(f[0]) as i32), bits(f[1])))
        .collect();
    AtomicMasses::from_pairs(&pairs)
}

/// G6. `squash_all` vs `toolkit::Squash` on 400 material lists (0-6
/// materials, a quarter of them sharing a composition object with an earlier
/// one) and 200 product lists (0-5 products, qualities mixed in about one in
/// eight). 2026-12-01: every outcome agrees; quantity, unit value and every
/// mass fraction bit-identical.
#[test]
fn g6_squash_matches_cyclus() {
    let m = masses();
    let mut s = Stats::default();
    let mut outcomes = 0;
    for f in gaps("SQM") {
        let n = int(f[1]) as usize;
        let mut at = 2;
        let mut comps: Vec<Composition> = Vec::new();
        let mut rs = Vec::new();
        for _ in 0..n {
            let share = int(f[at]) as usize;
            let q = bits(f[at + 1]);
            let uv = bits(f[at + 2]);
            let (map, next) = compmap(&f, at + 3);
            at = next;
            if share == comps.len() {
                match Composition::from_mass(map, &m) {
                    Ok(c) => comps.push(c),
                    Err(e) => panic!("{e:?}"),
                }
            }
            match Material::with_unit_value(q, comps[share].clone(), uv) {
                Ok(mat) => rs.push(Resource::from(mat)),
                Err(e) => panic!("{e:?}"),
            }
        }
        assert_eq!(f[at], "|");
        let out = &f[at + 1..];
        match squash_all(rs, &m) {
            Ok(Resource::Material(mat)) => {
                assert_ne!(out[0], "E3", "case {}: upstream refused, port squashed", f[0]);
                s.add(mat.quantity(), bits(out[0]));
                s.add(mat.unit_value(), bits(out[1]));
                let (want, _) = compmap(out, 2);
                let got: CompMap = mat.comp().mass().clone();
                s.add_map(&got, &want);
            }
            Ok(Resource::Product(_)) => panic!("materials squashed to a product"),
            Err(_) => assert_eq!(out[0], "E3", "case {}: port refused, upstream did not", f[0]),
        }
        outcomes += 1;
    }
    for f in gaps("SQP") {
        let n = int(f[1]) as usize;
        let mut rs = Vec::new();
        for k in 0..n {
            let qual = f[2 + 3 * k];
            let q = bits(f[3 + 3 * k]);
            let uv = bits(f[4 + 3 * k]);
            match Product::new(q, qual) {
                Ok(mut p) => {
                    p.set_unit_value(uv);
                    rs.push(Resource::from(p));
                }
                Err(e) => panic!("{e:?}"),
            }
        }
        let out = &f[3 + 3 * n..];
        match squash_all(rs, &m) {
            Ok(r) => {
                assert_ne!(out[0], "E3", "case {}: upstream refused, port squashed", f[0]);
                s.add(r.quantity(), bits(out[0]));
                s.add(r.unit_value(), bits(out[1]));
            }
            Err(_) => assert_eq!(out[0], "E3", "case {}: port refused, upstream did not", f[0]),
        }
        outcomes += 1;
    }
    s.report("Squash");
    eprintln!("Squash outcomes agree: {outcomes}");
    assert!(s.all_identical());
}

/// G7. `CommodityRecipeContext` vs upstream over 200 sequences of 40
/// operations (8000) on two contexts, `b` receiving each mutation with
/// probability 0.8 and occasionally replaced by a clone of `a`. Every query
/// answer (`out_commod`, `in_recipe`, `out_recipe`, `commod` on either
/// context, both commodity sets) and every `==`/`!=` is compared.
/// 2026-12-01: all agree, including the read-inserts quirk.
#[test]
fn g7_commodity_recipe_context_matches_cyclus() {
    let ids: Vec<i32> = gaps("CRCR").iter().map(|f| int(f[1]) as i32).collect();
    assert_eq!(ids.len(), 6);
    let mut a = CommodityRecipeContext::new();
    let mut b = CommodityRecipeContext::new();
    let mut case = -1;
    let mut compared = 0;
    for f in gaps("CRC") {
        let c = int(f[0]);
        if c != case {
            case = c;
            a = CommodityRecipeContext::new();
            b = CommodityRecipeContext::new();
        }
        let op = int(f[2]);
        let both = f[3] == "1";
        let c1 = hexstr(f[4]);
        let c2 = hexstr(f[5]);
        let r1 = hexstr(f[6]);
        let r2 = hexstr(f[7]);
        let id = ids[int(f[8]) as usize];
        assert_eq!(f[9], "|");
        let want = hexstr(f[10]);
        let got = match op {
            0 => {
                a.add_in_commod(&c1, &r1, &c2, &r2);
                if both {
                    b.add_in_commod(&c1, &r1, &c2, &r2);
                }
                String::new()
            }
            1 => {
                a.add_rsrc(&c1, id);
                if both {
                    b.add_rsrc(&c1, id);
                }
                String::new()
            }
            2 => {
                a.update_rsrc(&c1, id);
                if both {
                    b.update_rsrc(&c1, id);
                }
                String::new()
            }
            3 => {
                a.remove_rsrc(id);
                if both {
                    b.remove_rsrc(id);
                }
                String::new()
            }
            4 => {
                a.update_in_rec(&c1, &r1);
                if both {
                    b.update_in_rec(&c1, &r1);
                }
                String::new()
            }
            5 => hex(&a.out_commod(&c1)),
            6 => hex(&a.in_recipe(&c1)),
            7 => hex(&a.out_recipe(&c1)),
            8 => hex(&a.commod(id)),
            9 => {
                let set = |s: &std::collections::BTreeSet<String>| {
                    let mut o = s.len().to_string();
                    for x in s {
                        o.push(' ');
                        o.push_str(&hex(x));
                    }
                    o
                };
                format!("{} {}", set(a.in_commods()), set(a.out_commods()))
            }
            10 => format!("{} {}", u8::from(a == b), u8::from(a != b)),
            11 => {
                b = a.clone();
                String::new()
            }
            _ => hex(&b.commod(id)),
        };
        assert_eq!(got, want, "case {c} step {} op {op}", f[1]);
        compared += 1;
    }
    eprintln!("CommodityRecipeContext: {compared} operations agree");
    assert_eq!(compared, 8000);
}

fn hex(s: &str) -> String {
    let mut o = String::from("X");
    for b in s.bytes() {
        o.push_str(&format!("{b:02x}"));
    }
    o
}
