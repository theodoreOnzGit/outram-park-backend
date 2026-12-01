// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Reader for the kernel-differential fixture written by
//! `verification_and_validation/cyclus_kernel_differential/harness.cc`, and
//! the bit-level statistics every `cyclus_kernel_differential_*` test reports.
//!
//! Each fixture line is `TAG field ...`; doubles are the 16 hex digits of
//! their IEEE-754 bit pattern, so a value read here is the exact `f64` the
//! harness passed to libcyclus. Not every test binary uses every helper.
#![allow(dead_code)]

use std::collections::BTreeMap;

use kaki_bukit::comp_math::CompMap;
use kaki_bukit::composition::AtomicMasses;
use kaki_bukit::decay::{DecayChain, DecayData};
use kaki_bukit::nuclide::Nuc;

/// The harness output, committed beside the harness.
pub const FIXTURE: &str = include_str!(
    "../../verification_and_validation/cyclus_kernel_differential/output/kernel.txt"
);

/// The second-pass harness output (`harness_gaps.cc`): nucname converters,
/// `Position::ToString`, `Squash`, `CommodityRecipeContext`, tracked decay.
pub const GAPS: &str = include_str!(
    "../../verification_and_validation/cyclus_kernel_differential/output/gaps.txt"
);

/// Every record of [`GAPS`] with first word `tag`, split on spaces, tag
/// removed.
pub fn gaps(tag: &str) -> Vec<Vec<&'static str>> {
    GAPS.lines()
        .filter(|l| l.split(' ').next() == Some(tag))
        .map(|l| l.split(' ').skip(1).collect())
        .collect()
}

/// A string written by `harness_gaps.cc` as `X` + hex of its bytes.
pub fn hexstr(s: &str) -> String {
    let Some(h) = s.strip_prefix('X') else {
        panic!("fixture field {s:?} is not an X-hex string");
    };
    let mut out = Vec::with_capacity(h.len() / 2);
    for k in (0..h.len()).step_by(2) {
        match u8::from_str_radix(&h[k..k + 2], 16) {
            Ok(b) => out.push(b),
            Err(e) => panic!("bad hex in {s:?}: {e}"),
        }
    }
    match String::from_utf8(out) {
        Ok(v) => v,
        Err(e) => panic!("fixture string {s:?} is not UTF-8: {e}"),
    }
}

/// Every record with first word `tag`, split on spaces, tag removed.
pub fn recs(tag: &str) -> Vec<Vec<&'static str>> {
    FIXTURE
        .lines()
        .filter(|l| l.split(' ').next() == Some(tag))
        .map(|l| l.split(' ').skip(1).collect())
        .collect()
}

/// An `f64` from its 16-hex-digit bit pattern.
pub fn bits(s: &str) -> f64 {
    match u64::from_str_radix(s, 16) {
        Ok(b) => f64::from_bits(b),
        Err(e) => panic!("fixture field {s:?} is not a 16-hex-digit f64 bit pattern: {e}"),
    }
}

/// A decimal integer field.
pub fn int(s: &str) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v,
        Err(e) => panic!("fixture field {s:?} is not an integer: {e}"),
    }
}

/// A `CompMap` written as `n nuc bits nuc bits ...` starting at `f[at]`;
/// returns the map and the index just past it.
pub fn compmap(f: &[&str], at: usize) -> (CompMap, usize) {
    let n = int(f[at]) as usize;
    let mut m = CompMap::new();
    for k in 0..n {
        let nuc = int(f[at + 1 + 2 * k]) as i32;
        m.insert(Nuc(nuc), bits(f[at + 2 + 2 * k]));
    }
    (m, at + 1 + 2 * n)
}

/// Distance in units in the last place between two finite doubles
/// (0 for equal values, including `0.0` and `-0.0`).
pub fn ulps(a: f64, b: f64) -> u64 {
    fn ordered(x: f64) -> i128 {
        let b = x.to_bits() as i64;
        if b < 0 {
            i128::from(i64::MIN) - i128::from(b)
        } else {
            i128::from(b)
        }
    }
    if a == b {
        return 0;
    }
    (ordered(a) - ordered(b)).unsigned_abs() as u64
}

/// Comparison counts for one routine.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    /// Values compared.
    pub n: usize,
    /// Values with equal bit patterns (two NaNs count as identical).
    pub identical: usize,
    /// Worst `|port - cyclus| / |cyclus|` (absolute when cyclus is 0).
    pub worst_rel: f64,
    /// Worst distance in ulps.
    pub worst_ulp: u64,
}

impl Stats {
    /// Records one comparison of `port` against `cyclus`.
    pub fn add(&mut self, port: f64, cyclus: f64) {
        self.n += 1;
        if port.to_bits() == cyclus.to_bits() || (port.is_nan() && cyclus.is_nan()) {
            self.identical += 1;
            return;
        }
        let rel = if cyclus == 0.0 {
            (port - cyclus).abs()
        } else {
            ((port - cyclus) / cyclus).abs()
        };
        if rel > self.worst_rel || rel.is_nan() {
            self.worst_rel = rel;
        }
        let u = ulps(port, cyclus);
        if u > self.worst_ulp {
            self.worst_ulp = u;
        }
    }

    /// Compares two maps value by value; a key present in only one side is
    /// a structural mismatch, recorded as one non-identical comparison with
    /// relative difference infinity.
    pub fn add_map(&mut self, port: &CompMap, cyclus: &CompMap) {
        for (k, v) in cyclus {
            match port.get(k) {
                Some(p) => self.add(*p, *v),
                None => self.add(f64::INFINITY, *v),
            }
        }
        for k in port.keys() {
            if !cyclus.contains_key(k) {
                self.add(f64::INFINITY, 0.0);
            }
        }
    }

    /// `true` when every comparison was bit-identical.
    pub fn all_identical(&self) -> bool {
        self.n == self.identical
    }

    /// Prints one result line (run with `--nocapture` to see it).
    pub fn report(&self, what: &str) {
        eprintln!(
            "{what}: n={} bit-identical={} worst_rel={:e} worst_ulp={}",
            self.n, self.identical, self.worst_rel, self.worst_ulp
        );
    }
}

/// Counts of a boolean or outcome comparison.
#[derive(Debug, Default, Clone, Copy)]
pub struct Agree {
    /// Cases compared.
    pub n: usize,
    /// Cases with the same answer.
    pub same: usize,
}

impl Agree {
    /// Records one comparison.
    pub fn add(&mut self, same: bool) {
        self.n += 1;
        self.same += usize::from(same);
    }
    /// Prints one result line.
    pub fn report(&self, what: &str) {
        eprintln!("{what}: n={} agree={}", self.n, self.same);
    }
}

/// pyne decay data exported by the harness, as a port `DecayChain`, and
/// the atomic masses of every nuclide in it.
pub fn pyne_chain(cram: bool) -> (DecayChain, AtomicMasses, BTreeMap<i32, (f64, f64)>) {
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
