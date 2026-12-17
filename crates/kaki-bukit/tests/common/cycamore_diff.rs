// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Shared comparator for the CYCAMORE archetype differentials
//! (`verification_and_validation/cycamore_differential/`).
//!
//! A CYCLUS table is the CSV written by `run_cyclus.sh`:
//! `time,sender,receiver,commodity,quantity,composition`, quantity at 17
//! significant digits and composition as `nucid=massfrac;...` (sorted by
//! nucid, empty for a product). The port side is built from
//! [`Simulation::transactions`]: the delivered resource's quantity and its
//! normalised mass fractions.
//!
//! Rows are compared after sorting both sides by (time, sender, receiver,
//! commodity, quantity). CYCLUS lists a step's rows in heap-address order of
//! the two traders (`trade_executor.h`, gh:#1431 README), which carries no
//! meaning, so emitted order is reported but never asserted.

#![allow(dead_code)]

use kaki_bukit::agents::Simulation;

/// One transaction row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub time: i64,
    pub sender: String,
    pub receiver: String,
    pub commodity: String,
    pub qty: f64,
    /// Mass fractions by nucid, sorted by nucid. Empty for a product.
    pub comp: Vec<(i32, f64)>,
}

/// Parses a `run_cyclus.sh` transaction table.
pub fn parse(csv: &str) -> Vec<Row> {
    csv.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.trim_end_matches('\r').splitn(6, ',').collect();
            let comp_field = match f.get(5) {
                Some(c) => c.trim_matches('"'),
                None => "",
            };
            let comp = if comp_field.is_empty() {
                Vec::new()
            } else {
                comp_field
                    .split(';')
                    .map(|kv| {
                        let (k, v) = match kv.split_once('=') {
                            Some(pair) => pair,
                            None => panic!("composition entry {kv:?} is not nucid=frac"),
                        };
                        (parse_i32(k), parse_f64(v))
                    })
                    .collect()
            };
            Row {
                time: match f[0].parse::<i64>() {
                    Ok(t) => t,
                    Err(e) => panic!("time {:?}: {e}", f[0]),
                },
                sender: f[1].trim_matches('"').to_string(),
                receiver: f[2].trim_matches('"').to_string(),
                commodity: f[3].trim_matches('"').to_string(),
                qty: parse_f64(f[4]),
                comp,
            }
        })
        .collect()
}

fn parse_i32(s: &str) -> i32 {
    match s.parse::<i32>() {
        Ok(v) => v,
        Err(e) => panic!("integer {s:?}: {e}"),
    }
}

fn parse_f64(s: &str) -> f64 {
    match s.parse::<f64>() {
        Ok(v) => v,
        Err(e) => panic!("float {s:?}: {e}"),
    }
}

/// The prototype name of `id`; a transaction naming an unknown agent is a
/// driver bug, so it panics with that reason.
pub fn prototype(sim: &Simulation, id: kaki_bukit::agent::AgentId) -> String {
    match sim.info(id) {
        Ok(info) => info.prototype.clone(),
        Err(e) => panic!("transaction names agent {id:?} that does not exist: {e:?}"),
    }
}

/// Unwraps a port result in a test, panicking with `what` and the error.
pub fn ok<T>(r: kaki_bukit::error::Result<T>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what}: {e:?}"),
    }
}

/// The port's transactions as rows, in the order the exchange produced them.
pub fn port_rows(sim: &Simulation) -> Vec<Row> {
    sim.transactions()
        .iter()
        .map(|t| {
            let comp = match t.resource.as_material() {
                Some(m) => m
                    .comp()
                    .normalized_mass()
                    .into_iter()
                    .filter(|(_, v)| *v != 0.0)
                    .map(|(n, v)| (n.0, v))
                    .collect(),
                None => Vec::new(),
            };
            Row {
                time: t.time,
                sender: prototype(sim, t.sender),
                receiver: prototype(sim, t.receiver),
                commodity: t.commodity.clone(),
                qty: t.amt,
                comp,
            }
        })
        .collect()
}

/// [`port_rows`], with CYCLUS's recording rule for recipe compositions.
/// Moved here from `cycamore_differential_fuelfab.rs` (2026-12-01) so any
/// archetype differential can use it; `port_rows` itself is unchanged.
///
/// CYCLUS writes a composition's `Compositions` rows once, as
/// `Normalize(mass(), 1)`. A recipe is written at input load and rebuilt
/// from those rows with `recorded_ = true`, so a material still carrying the
/// recipe is reported with the recipe's mass map **as loaded** — not
/// normalised a second time, which can move the last bit. The shared
/// `port_rows` always normalises; here a material whose composition equals
/// a context recipe (by object identity, `Composition::same_object`, as upstream compares
/// pointers)
/// reports that recipe's mass map unchanged. Every other composition is
/// recorded fresh, as `port_rows` does.
pub fn port_rows_recorded(sim: &Simulation) -> Vec<Row> {
    let ctx = sim.context();
    let mut rows = port_rows(sim);
    for (row, t) in rows.iter_mut().zip(sim.transactions()) {
        let Some(m) = t.resource.as_material() else { continue };
        for name in ctx.recipe_names() {
            let r = ok(ctx.recipe(name), "recipe");
            if r.same_object(m.comp()) {
                row.comp = r.mass().iter().filter(|(_, v)| **v != 0.0).map(|(n, v)| (n.0, *v)).collect();
                break;
            }
        }
    }
    rows
}

/// The outcome of comparing one case.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub port_rows: usize,
    pub cyclus_rows: usize,
    /// Rows whose endpoints, commodity and time agree after sorting.
    pub matched_keys: usize,
    /// Of those, rows with a bit-identical quantity.
    pub qty_identical: usize,
    /// Of those, rows whose every mass fraction is bit-identical (and whose
    /// nuclide sets agree).
    pub comp_identical: usize,
    /// Worst relative quantity difference over matched rows.
    pub worst_qty_rel: f64,
    /// Worst relative mass-fraction difference over matched rows, taken over
    /// the union of nuclides (a nuclide missing on one side counts as 0).
    pub worst_comp_rel: f64,
    /// Worst absolute mass-fraction difference, the same way.
    pub worst_comp_abs: f64,
    /// First differing sorted row, for the report.
    pub first_diff: Option<(Row, Row)>,
}

fn key(r: &Row) -> (i64, String, String, String) {
    (r.time, r.sender.clone(), r.receiver.clone(), r.commodity.clone())
}

fn sort(v: &mut [Row]) {
    v.sort_by(|a, b| key(a).cmp(&key(b)).then(a.qty.total_cmp(&b.qty)));
}

fn rel(a: f64, b: f64) -> f64 {
    if a == b {
        0.0
    } else {
        ((a - b) / b.abs().max(a.abs())).abs()
    }
}

/// Compares port rows with CYCLUS rows.
pub fn compare(port: &[Row], cy: &[Row]) -> Outcome {
    let mut p = port.to_vec();
    let mut c = cy.to_vec();
    sort(&mut p);
    sort(&mut c);
    let mut o = Outcome {
        port_rows: p.len(),
        cyclus_rows: c.len(),
        ..Outcome::default()
    };
    for (a, b) in p.iter().zip(&c) {
        if key(a) != key(b) {
            if o.first_diff.is_none() {
                o.first_diff = Some((a.clone(), b.clone()));
            }
            continue;
        }
        o.matched_keys += 1;
        if a.qty.to_bits() == b.qty.to_bits() {
            o.qty_identical += 1;
        }
        o.worst_qty_rel = o.worst_qty_rel.max(rel(a.qty, b.qty));
        let mut nucs: Vec<i32> = a.comp.iter().chain(&b.comp).map(|x| x.0).collect();
        nucs.sort_unstable();
        nucs.dedup();
        let get = |v: &[(i32, f64)], n: i32| v.iter().find(|x| x.0 == n).map_or(0.0, |x| x.1);
        let mut all_bits = a.comp.len() == b.comp.len();
        for n in nucs {
            let (x, y) = (get(&a.comp, n), get(&b.comp, n));
            if x.to_bits() != y.to_bits() {
                all_bits = false;
            }
            o.worst_comp_rel = o.worst_comp_rel.max(rel(x, y));
            o.worst_comp_abs = o.worst_comp_abs.max((x - y).abs());
        }
        if all_bits {
            o.comp_identical += 1;
        }
        if (a.qty.to_bits() != b.qty.to_bits() || !all_bits) && o.first_diff.is_none() {
            o.first_diff = Some((a.clone(), b.clone()));
        }
    }
    o
}

/// Prints the outcome in one line (captured by `cargo test -- --nocapture`).
pub fn report(case: &str, o: &Outcome) {
    eprintln!(
        "{case}: rows port={} cyclus={} keys-matched={} qty-bit-identical={} comp-bit-identical={} \
         worst-qty-rel={:e} worst-comp-rel={:e} worst-comp-abs={:e}",
        o.port_rows,
        o.cyclus_rows,
        o.matched_keys,
        o.qty_identical,
        o.comp_identical,
        o.worst_qty_rel,
        o.worst_comp_rel,
        o.worst_comp_abs
    );
    if let Some((a, b)) = &o.first_diff {
        eprintln!("  first difference:\n    port   {a:?}\n    cyclus {b:?}");
    }
}

/// The default pass criterion: same row count, every key matched, every
/// quantity bit-identical, and every mass fraction within `comp_rel`
/// relative (0.0 demands bit-identity). A test that needs looser numbers
/// says why in its own doc comment, per the workspace round-off rule.
pub fn assert_identical(case: &str, o: &Outcome, comp_rel: f64) {
    report(case, o);
    assert_eq!(o.port_rows, o.cyclus_rows, "{case}: row count differs");
    assert_eq!(o.matched_keys, o.cyclus_rows, "{case}: rows differ in time/sender/receiver/commodity");
    assert_eq!(o.qty_identical, o.cyclus_rows, "{case}: quantity not bit-identical (worst {:e})", o.worst_qty_rel);
    if comp_rel == 0.0 {
        assert_eq!(o.comp_identical, o.cyclus_rows, "{case}: composition not bit-identical (worst {:e})", o.worst_comp_rel);
    } else {
        assert!(o.worst_comp_rel <= comp_rel, "{case}: composition worst rel {:e} > {comp_rel:e}", o.worst_comp_rel);
    }
}
