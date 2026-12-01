// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! Exchange-kernel differential against libcyclus built at the pinned commit
//! d4faab7: `cyc_limits`, the exchange graph and greedy solver (with and
//! without the preconditioner), and the translation layer.
//!
//! # Methodology
//!
//! `verification_and_validation/cyclus_exchange_differential/harness.cc`
//! links the pinned `libcyclus.so` and calls upstream's own routines,
//! unmodified, on inputs it generates itself from a fixed-seed
//! `std::mt19937_64` (seed printed on the first line). It prints every input
//! and output double as its 64-bit pattern, so the tests below replay the
//! identical inputs through the port and compare **bit for bit**. Predictions
//! were committed before the first comparison (`PREDICTIONS.md`). Three
//! sections:
//!
//! 1. **`cyc_limits`** — `eps()`, `eps_rsrc()`, and `AlmostEq`, `IsNegative`,
//!    `boost::math::float_distance` on a grid of boundary values (±0,
//!    subnormals, `eps()` ± 3 ULP, ±`DBL_MAX`, ±inf, NaN) crossed with itself,
//!    plus random near-equal, raw-bit and `eps`-scale pairs.
//! 2. **Graph + greedy solver** — 28 hand-picked graphs (empty, no arcs, zero
//!    target, total ties, the unlimited sentinel, NaN capacities, exclusive
//!    quantities at −3…+3 ULP, agent-id tie-breaks) and 1500 random ones
//!    (0–4 request and supply groups, 0–3 capacities per group with the
//!    sentinel and exact 0 drawn on purpose, exclusive nodes with near-ULP
//!    copies of request quantities, dyadic or continuous preferences, unit
//!    capacities including 0), each solved in 8 configurations:
//!    `exclusive_orders` on/off × no conditioner / default / commodity
//!    weights `END` / `REVERSE`. Compared: error vs success, objective, the
//!    match list `(unode, vnode, qty)` in order, the final request-group
//!    order and each group's final node order.
//! 3. **Translation** — `RequestPortfolio`/`BidPortfolio` of `Product`s with
//!    mutual requests, exclusive requests and bids, bid preferences (or the
//!    request's), and capacity constraints whose converters are `Quantity`,
//!    `Scaled(c)` or `Constant(c)` (C++ functors in the same operation order),
//!    through `ExchangeTranslator::Translate`, the default `GreedySolver`, and
//!    `BackTranslateSolution`. Compared: portfolio quantity, every group
//!    capacity, node, arc (preference, exclusivity, `excl_val`, both unit
//!    capacity vectors), every trade `(request, bid, amt)` and the objective.
//!    Upstream iterates `std::set<Bid<T>*>` in heap-address order; the port is
//!    fed its bids in the order the harness reports upstream iterated them,
//!    which is the meaningful comparison (see Results).
//!
//! # Results (2026-12-01, libcyclus d4faab7, Boost 1.85, seed `6379636c75735845`)
//!
//! | Routine | n | bit-identical | worst diff |
//! |---|---|---|---|
//! | `eps()`, `eps_rsrc()` | 2 | 2 | 0 |
//! | `AlmostEq` | 8601 | 8601 | 0 |
//! | `IsNegative` | 8601 | 8601 | 0 |
//! | `float_distance`, finite pairs | 8304 | 8304 | 0 |
//! | `float_distance`, non-finite pairs | 297 | — | Boost throws `domain_error` on all 297; the port returns a number by design |
//! | greedy solve, configurations | 12224 (1528 graphs × 8) | 12224 | 0 |
//! | … of which both sides error | 292 | 292 | 254 over-match `ValueError`s, 38 `domain_error`s |
//! | … matches `(unode, vnode, qty)` | 17206 | 17206 | 0 |
//! | translation cases | 1002 | 1002 | 0 |
//! | … translated-graph lines (groups, nodes, arcs, unit caps) | 21053 | 21053 | 0 |
//! | … trades | 2577 | 2577 | 0 |
//!
//! Every count is asserted below, so a change in the port that moves one
//! fails here.
//!
//! **Port defects this differential found and that were fixed** (the first
//! runs differed; each fix follows upstream and is commented where it lives):
//!
//! 1. `limits::float_distance` subtracted bit patterns in `i64`, which
//!    overflowed — a panic under the release overflow checks — for opposite
//!    signs at magnitude ≳ 1, *reachable from the greedy solver*; and where it
//!    did not overflow it rounded once where Boost rounds per partial sum
//!    (last-bit differences above 2^53). Now a step-for-step translation of
//!    Boost's algorithm: 8304/8304 identical.
//! 2. `GreedySolver::capacity_node` folded the per-constraint caps from
//!    ±infinity; upstream's `std::min_element`/`max_element` return a NaN
//!    (`0/0`, a group capacity consumed to exactly 0 against a unit capacity
//!    of 0) when it is the *first* element, which ends up disabling the node's
//!    constraints (upstream then throws its over-match `ValueError`).
//! 3. The exclusivity adjustment passed `tomatch = -inf` (a group capacity
//!    rounded below zero over a unit capacity of 0) to `float_distance`,
//!    where Boost throws; the port silently rejected the match. Now an error
//!    (`limits::float_distance_checked`), as upstream.
//!
//!    Count of differing configurations: 362 of 12224 in the first complete
//!    run (after fix 1), 24 after fix 2, 0 after fix 3.
//!
//! **Upstream heap-address dependence, measured.** (a) `AvgPref` sums a
//! `std::map<Arc,double>` ordered by node *pointers*: in 4988 of the 12224
//! configurations some request node's map iterated in non-insertion order,
//! and in 1307 that changed an average preference in the last bits — yet in
//! **0** did it change a solution, because no two request nodes' averages
//! were close enough for the reordering to cross. Preferences drawn from a
//! dyadic set cannot show it at all. (b) `BidPortfolio::bids()` is a
//! `std::set<Bid<T>*>` ordered by *address*: in 821 of 1002 translation
//! cases it iterated bids in an order other than creation, and entering the
//! port's bids in creation order instead would have changed the trades in
//! 125 cases (the stable-sort tie between equal-preference arcs from one
//! bidder to one request, e.g. translation case 0). That is why the port is
//! fed upstream's printed iteration order: the address order is an
//! allocator accident, not a reference. The run is reproducible for this
//! binary (two runs, `cmp` identical), not across allocators.

use std::collections::BTreeMap;

use kaki_bukit::agent::AgentId;
use kaki_bukit::exchange::bid::Bid;
use kaki_bukit::exchange::constraint::{CapacityConstraint, Converter};
use kaki_bukit::exchange::graph::{ExchangeGraph, ExchangeNode, NodeId};
use kaki_bukit::exchange::greedy::GreedySolver;
use kaki_bukit::exchange::portfolio::{BidPortfolio, RequestPortfolio};
use kaki_bukit::exchange::preconditioner::{GreedyPreconditioner, WgtOrder};
use kaki_bukit::exchange::request::{Request, RequestId};
use kaki_bukit::exchange::translate::ExchangeContext;
use kaki_bukit::limits::{almost_eq, float_distance, is_negative, EPS, EPS_RSRC};
use kaki_bukit::product::Product;
use kaki_bukit::resource::Resource;

const OUT: &str =
    include_str!("../verification_and_validation/cyclus_exchange_differential/out.txt");

/// Unwraps a port call made while *building* an input. An `Err` here means
/// the harness produced an input the port's constructors reject, so no
/// comparison is possible; the panic says which call.
fn setup<T, E: core::fmt::Debug>(r: Result<T, E>, what: &str) -> T {
    match r {
        Ok(v) => v,
        Err(e) => panic!("{what} rejected a harness input: {e:?}"),
    }
}

fn hx(s: &str) -> f64 {
    match u64::from_str_radix(s, 16) {
        Ok(u) => f64::from_bits(u),
        Err(e) => panic!("harness output holds a malformed bit pattern {s:?}: {e}"),
    }
}

fn int(s: &str) -> i64 {
    match s.parse::<i64>() {
        Ok(v) => v,
        Err(e) => panic!("harness output holds a malformed integer {s:?}: {e}"),
    }
}

fn idx(s: &str) -> usize {
    match s.parse::<usize>() {
        Ok(v) => v,
        Err(e) => panic!("harness output holds a malformed index {s:?}: {e}"),
    }
}

fn rel(a: f64, b: f64) -> f64 {
    if a.to_bits() == b.to_bits() {
        0.0
    } else {
        ((a - b) / b).abs()
    }
}

// ------------------------------------------------------------------ limits --

/// Tallies for one compared routine.
#[derive(Default, Debug)]
struct Tally {
    n: usize,
    identical: usize,
    worst_rel: f64,
    worst_ulp: f64,
}

impl Tally {
    fn add(&mut self, got: f64, want: f64) {
        self.n += 1;
        if got.to_bits() == want.to_bits() {
            self.identical += 1;
        } else {
            self.worst_rel = self.worst_rel.max(rel(got, want));
            self.worst_ulp = self.worst_ulp.max(float_distance(want, got).abs());
        }
    }
}

/// `cyc_limits`. Boost throws `domain_error` for a non-finite argument, which
/// the harness records as `THROW`; the port returns a number there by design
/// (`float_distance` doc), so those pairs are counted apart and not compared.
#[test]
fn cyc_limits_match_libcyclus() {
    let mut eps_ok = 0;
    let mut ae = Tally::default();
    let mut neg = Tally::default();
    let mut fd = Tally::default();
    let mut fd_throw = 0usize;
    let mut fd_throw_nonfinite = 0usize;
    let mut fd_diff: Vec<(f64, f64, f64, f64)> = Vec::new();
    for l in OUT.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        match w[0] {
            "eps" => {
                assert_eq!(hx(w[1]).to_bits(), EPS.to_bits(), "eps()");
                eps_ok += 1;
            }
            "eps_rsrc" => {
                assert_eq!(hx(w[1]).to_bits(), EPS_RSRC.to_bits(), "eps_rsrc()");
                eps_ok += 1;
            }
            "lim" => {
                let a = hx(w[1]);
                let b = hx(w[2]);
                ae.add(f64::from(u8::from(almost_eq(a, b))), f64::from(int(w[3]) as u8));
                neg.add(f64::from(u8::from(is_negative(a))), f64::from(int(w[4]) as u8));
                if w[5] == "THROW" {
                    fd_throw += 1;
                    fd_throw_nonfinite += usize::from(!a.is_finite() || !b.is_finite());
                } else {
                    let want = hx(w[5]);
                    let got = float_distance(a, b);
                    fd.add(got, want);
                    if got.to_bits() != want.to_bits() {
                        fd_diff.push((a, b, got, want));
                    }
                }
            }
            _ => {}
        }
    }
    println!("eps/eps_rsrc identical: {eps_ok}");
    println!("AlmostEq   {ae:?}");
    println!("IsNegative {neg:?}");
    println!("float_distance {fd:?}; THROW {fd_throw} (non-finite {fd_throw_nonfinite})");
    for d in fd_diff.iter().take(5) {
        println!("  fd diff a={:e} b={:e} port={:e} boost={:e}", d.0, d.1, d.2, d.3);
    }
    assert_eq!(eps_ok, 2);
    assert_eq!((ae.n, ae.identical), (8601, 8601));
    assert_eq!((neg.n, neg.identical), (8601, 8601));
    assert_eq!((fd_throw, fd_throw_nonfinite), (297, 297), "Boost threw on a finite pair");
    assert_eq!((fd.n, fd.identical), (8304, 8304), "float_distance differs");
}

// ------------------------------------------------------------------- graph --

#[derive(Debug, Clone)]
struct GNode {
    supply: bool,
    grp: usize,
    qty: f64,
    excl: bool,
    commod: String,
    agent: i64,
}

#[derive(Debug, Clone)]
struct GArc {
    u: usize,
    v: usize,
    pref: f64,
    ucaps: Vec<f64>,
    vcaps: Vec<f64>,
}

#[derive(Debug, Clone, Default)]
struct GSpec {
    id: usize,
    rqty: Vec<f64>,
    rcaps: Vec<Vec<f64>>,
    scaps: Vec<Vec<f64>>,
    nodes: Vec<GNode>,
    arcs: Vec<GArc>,
    weights: BTreeMap<String, f64>,
}

/// Upstream's outcome of one configuration.
#[derive(Debug, Clone, Default)]
struct GRes {
    threw: bool,
    obj: f64,
    matches: Vec<(usize, usize, u64)>,
    rgorder: Vec<usize>,
    norder: Vec<Vec<usize>>,
    /// Request nodes whose `prefs` map upstream iterated in an order other
    /// than arc insertion (heap-address order): node -> bid nodes in order.
    prefo: BTreeMap<usize, Vec<usize>>,
}

fn caps(w: &[&str]) -> (Vec<f64>, usize) {
    let n = idx(w[0]);
    ((1..=n).map(|i| hx(w[i])).collect(), n + 1)
}

/// Parses every `graph` block and its eight `res` blocks.
fn parse_graphs() -> Vec<(GSpec, Vec<GRes>)> {
    let mut out: Vec<(GSpec, Vec<GRes>)> = Vec::new();
    for l in OUT.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        match w[0] {
            "graph" => out.push((
                GSpec {
                    id: idx(w[1]),
                    ..GSpec::default()
                },
                vec![GRes::default(); 8],
            )),
            "rg" => {
                if let Some((s, _)) = out.last_mut() {
                    s.rqty.push(hx(w[1]));
                    s.rcaps.push(caps(&w[2..]).0);
                }
            }
            "sg" => {
                if let Some((s, _)) = out.last_mut() {
                    s.scaps.push(caps(&w[1..]).0);
                }
            }
            "node" => {
                if let Some((s, _)) = out.last_mut() {
                    s.nodes.push(GNode {
                        supply: w[1] == "s",
                        grp: idx(w[2]),
                        qty: hx(w[3]),
                        excl: w[4] == "1",
                        commod: w[5].to_string(),
                        agent: int(w[6]),
                    });
                }
            }
            "arc" => {
                if let Some((s, _)) = out.last_mut() {
                    let (uc, k) = caps(&w[4..]);
                    let (vc, _) = caps(&w[4 + k..]);
                    s.arcs.push(GArc {
                        u: idx(w[1]),
                        v: idx(w[2]),
                        pref: hx(w[3]),
                        ucaps: uc,
                        vcaps: vc,
                    });
                }
            }
            "weights" => {
                if let Some((s, _)) = out.last_mut() {
                    let n = idx(w[1]);
                    for i in 0..n {
                        s.weights.insert(w[2 + 2 * i].to_string(), hx(w[3 + 2 * i]));
                    }
                }
            }
            "res" | "m" | "rgorder" | "norder" | "prefo" => {
                if let Some((s, rs)) = out.last_mut() {
                    assert_eq!(idx(w[1]), s.id, "result line outside its graph block");
                    let r = &mut rs[idx(w[2])];
                    match w[0] {
                        "res" => {
                            r.threw = w[3] == "THROW";
                            if !r.threw {
                                r.obj = hx(w[4]);
                            }
                        }
                        "m" => r.matches.push((idx(w[3]), idx(w[4]), hx(w[5]).to_bits())),
                        "rgorder" => r.rgorder = w[3..].iter().map(|x| idx(x)).collect(),
                        "norder" => r.norder.push(w[4..].iter().map(|x| idx(x)).collect()),
                        _ => {
                            r.prefo
                                .insert(idx(w[3]), w[4..].iter().map(|x| idx(x)).collect());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Builds the port's graph exactly as the harness built upstream's:
/// request groups, then supply groups, nodes in spec order, arcs in spec
/// order with both preference copies and both unit-capacity vectors.
fn build_graph(s: &GSpec) -> ExchangeGraph {
    let mut g = ExchangeGraph::new();
    let mut rg = Vec::new();
    let mut sg = Vec::new();
    for (q, cs) in s.rqty.iter().zip(&s.rcaps) {
        let id = g.add_request_group(*q);
        for c in cs {
            setup(g.add_capacity(id, *c), "add_capacity");
        }
        rg.push(id);
    }
    for cs in &s.scaps {
        let id = g.add_supply_group();
        for c in cs {
            setup(g.add_capacity(id, *c), "add_capacity");
        }
        sg.push(id);
    }
    for n in &s.nodes {
        let mut node = ExchangeNode::new(n.qty)
            .exclusive(n.excl)
            .commodity(&n.commod);
        if n.agent >= 0 {
            node = node.agent(AgentId(n.agent as usize));
        }
        let grp = if n.supply { sg[n.grp] } else { rg[n.grp] };
        setup(g.add_node(grp, node), "add_node");
    }
    for a in &s.arcs {
        let id = setup(g.add_arc(NodeId(a.u), NodeId(a.v)), "add_arc");
        setup(g.set_arc_pref(id, a.pref), "set_arc_pref");
        let u = setup(g.node_mut(NodeId(a.u)), "node_mut");
        u.prefs.insert(id, a.pref);
        u.unit_capacities.insert(id, a.ucaps.clone());
        let v = setup(g.node_mut(NodeId(a.v)), "node_mut");
        v.unit_capacities.insert(id, a.vcaps.clone());
    }
    g
}

fn solver_for(s: &GSpec, cfg: usize) -> GreedySolver {
    let cond = match cfg >> 1 {
        0 => None,
        1 => Some(GreedyPreconditioner::new()),
        2 => Some(GreedyPreconditioner::with_weights_ordered(
            s.weights.clone(),
            WgtOrder::HeaviestFirst,
        )),
        _ => Some(GreedyPreconditioner::with_weights_ordered(
            s.weights.clone(),
            WgtOrder::Reverse,
        )),
    };
    GreedySolver::new()
        .with_exclusive_orders(cfg & 1 == 1)
        .with_conditioner(cond)
}

/// The port's outcome in the harness's terms.
fn port_result(s: &GSpec, cfg: usize) -> GRes {
    let mut g = build_graph(s);
    let mut solver = solver_for(s, cfg);
    let mut r = GRes::default();
    match solver.solve(&mut g) {
        Ok(obj) => r.obj = obj,
        Err(_) => {
            r.threw = true;
            return r;
        }
    }
    for m in g.matches() {
        let a = setup(g.arc(m.arc), "arc");
        r.matches.push((a.unode().0, a.vnode().0, m.qty.to_bits()));
    }
    r.rgorder = g.request_groups().iter().map(|x| x.0).collect();
    for i in 0..s.rqty.len() {
        let grp = setup(g.group(kaki_bukit::exchange::graph::GroupId(i)), "group");
        r.norder.push(grp.nodes().iter().map(|x| x.0).collect());
    }
    r
}

/// `true` if some request node's average preference summed in upstream's
/// heap-address order differs in any bit from the insertion-order sum the
/// port uses. This is the only way the two can legitimately disagree.
fn address_order_changes_avg(s: &GSpec, r: &GRes) -> bool {
    for (node, order) in &r.prefo {
        let mut by_v: BTreeMap<usize, f64> = BTreeMap::new();
        for a in s.arcs.iter().filter(|a| a.u == *node) {
            by_v.insert(a.v, a.pref);
        }
        let ins: f64 = s.arcs.iter().filter(|a| a.u == *node).fold(0.0, |t, a| t + a.pref);
        let addr: f64 = order.iter().fold(0.0, |t, v| match by_v.get(v) {
            Some(p) => t + p,
            None => panic!("prefs map names bid node {v} with no arc from {node}"),
        });
        if ins.to_bits() != addr.to_bits() {
            return true;
        }
    }
    false
}

#[test]
fn greedy_solver_matches_libcyclus() {
    let graphs = parse_graphs();
    let mut n_cfg = 0;
    let mut identical = 0;
    let mut threw_both = 0;
    let mut n_matches = 0;
    let mut addr_explained = 0;
    let mut addr_reordered = 0;
    let mut addr_sum_differs = 0;
    let mut unexplained: Vec<(usize, usize, String)> = Vec::new();
    for (s, rs) in &graphs {
        for (cfg, want) in rs.iter().enumerate() {
            n_cfg += 1;
            let addr = !want.prefo.is_empty();
            addr_reordered += usize::from(addr);
            let addr_diff = address_order_changes_avg(s, want);
            addr_sum_differs += usize::from(addr_diff);
            let got = port_result(s, cfg);
            let same = got.threw == want.threw
                && (got.threw
                    || (got.obj.to_bits() == want.obj.to_bits()
                        && got.matches == want.matches
                        && got.rgorder == want.rgorder
                        && got.norder == want.norder));
            if same {
                identical += 1;
                threw_both += usize::from(got.threw);
                n_matches += got.matches.len();
            } else if addr_diff {
                addr_explained += 1;
            } else {
                unexplained.push((
                    s.id,
                    cfg,
                    format!(
                        "threw {}/{} obj {:e}/{:e} matches {:?} / {:?} rg {:?}/{:?} n {:?}/{:?}",
                        got.threw,
                        want.threw,
                        got.obj,
                        want.obj,
                        got.matches,
                        want.matches,
                        got.rgorder,
                        want.rgorder,
                        got.norder,
                        want.norder
                    ),
                ));
            }
        }
    }
    println!(
        "graphs {} configs {n_cfg}: identical {identical} (both threw {threw_both}, \
         matches compared {n_matches}); address-order map seen {addr_reordered}, \
         changes an average {addr_sum_differs}, explains a difference {addr_explained}; \
         unexplained {}",
        graphs.len(),
        unexplained.len()
    );
    for u in unexplained.iter().take(10) {
        println!("  graph {} cfg {}: {}", u.0, u.1, u.2);
    }
    assert!(unexplained.is_empty(), "{} unexplained differences", unexplained.len());
    assert_eq!(graphs.len(), 1528);
    assert_eq!((n_cfg, identical, threw_both, n_matches), (12224, 12224, 292, 17206));
    assert_eq!((addr_reordered, addr_sum_differs, addr_explained), (4988, 1307, 0));
}

// ------------------------------------------------------------- translation --

#[derive(Debug, Clone, Default)]
struct TCase {
    id: usize,
    ragent: Vec<usize>,
    reqs: Vec<Vec<(f64, String, f64, bool)>>,
    mutual: BTreeMap<usize, Vec<usize>>,
    rcons: Vec<Vec<(f64, i64, f64)>>,
    rpqty: Vec<f64>,
    bagent: Vec<usize>,
    bids: Vec<Vec<(usize, usize, f64, bool, f64)>>,
    bcons: Vec<Vec<(f64, i64, f64)>>,
    bidorder: Vec<Vec<usize>>,
    /// Upstream's translated graph, as printed lines (normalised words).
    graph_lines: Vec<String>,
    trades: Vec<(usize, usize, usize, usize, u64)>,
    obj: Option<f64>,
    threw: bool,
}

fn parse_trans() -> Vec<TCase> {
    let mut out: Vec<TCase> = Vec::new();
    for l in OUT.lines() {
        let w: Vec<&str> = l.split(' ').collect();
        if w[0] == "tcase" {
            out.push(TCase {
                id: idx(w[1]),
                ..TCase::default()
            });
            continue;
        }
        let Some(t) = out.last_mut() else { continue };
        match w[0] {
            "rp" => {
                t.ragent.push(idx(w[2]));
                t.reqs.push(Vec::new());
                t.rcons.push(Vec::new());
            }
            "req" => t.reqs[idx(w[1])].push((hx(w[3]), w[4].to_string(), hx(w[5]), w[6] == "1")),
            "mutual" => {
                t.mutual
                    .insert(idx(w[1]), w[2..].iter().map(|x| idx(x)).collect());
            }
            "rcon" => t.rcons[idx(w[1])].push((hx(w[2]), int(w[3]), hx(w[4]))),
            "rpqty" => t.rpqty.push(hx(w[2])),
            "bp" => {
                t.bagent.push(idx(w[2]));
                t.bids.push(Vec::new());
                t.bcons.push(Vec::new());
            }
            "bid" => t.bids[idx(w[1])].push((idx(w[3]), idx(w[4]), hx(w[5]), w[6] == "1", hx(w[7]))),
            "bcon" => t.bcons[idx(w[1])].push((hx(w[2]), int(w[3]), hx(w[4]))),
            "bidorder" => t.bidorder.push(w[2..].iter().map(|x| idx(x)).collect()),
            "tg_rg" | "tg_sg" | "tg_node" | "tg_arc" => t.graph_lines.push(l.to_string()),
            "tg" | "tr" => t.threw = true,
            "tr_trade" => t.trades.push((
                idx(w[1]),
                idx(w[2]),
                idx(w[3]),
                idx(w[4]),
                hx(w[5]).to_bits(),
            )),
            "tr_obj" => t.obj = Some(hx(w[1])),
            _ => {}
        }
    }
    out
}

fn converter(kind: i64, c: f64) -> Converter {
    match kind {
        1 => Converter::Scaled(c),
        2 => Converter::Constant(c),
        _ => Converter::Quantity,
    }
}

fn product(q: f64) -> Resource {
    Resource::from(setup(Product::new(q, "q"), "Product::new"))
}

/// The port's view of one translation case. `order[q]` lists bid creation
/// indices in the order they are entered into portfolio `q`.
struct TPort {
    graph_lines: Vec<String>,
    trades: Vec<(usize, usize, usize, usize, u64)>,
    obj: f64,
    rpqty: Vec<f64>,
}

fn port_translate(t: &TCase, order: &[Vec<usize>]) -> Result<TPort, String> {
    let mut ctx = ExchangeContext::new();
    let mut rpqty = Vec::new();
    for (p, reqs) in t.reqs.iter().enumerate() {
        let mut rp = RequestPortfolio::new();
        for (q, c, pref, ex) in reqs {
            let r = setup(
                Request::new(product(*q), AgentId(t.ragent[p]), c, *pref, *ex),
                "Request::new",
            );
            setup(rp.add_request(r), "add_request");
        }
        if let Some(m) = t.mutual.get(&p) {
            setup(rp.add_mutual_reqs(m), "add_mutual_reqs");
        }
        for (cap, k, c) in &t.rcons[p] {
            rp.add_constraint(setup(
                CapacityConstraint::with_converter(*cap, converter(*k, *c)),
                "CapacityConstraint",
            ));
        }
        rpqty.push(rp.qty());
        ctx.add_request_portfolio(rp);
    }
    for (q, bids) in t.bids.iter().enumerate() {
        let mut bp = BidPortfolio::new();
        for &j in &order[q] {
            let (rp, ri, qty, ex, pref) = bids[j];
            let mut b = setup(
                Bid::new(
                    RequestId {
                        portfolio: rp,
                        index: ri,
                    },
                    product(qty),
                    AgentId(t.bagent[q]),
                    ex,
                ),
                "Bid::new",
            );
            if !pref.is_nan() {
                b = setup(b.with_preference(pref), "with_preference");
            }
            setup(bp.add_bid(b), "add_bid");
        }
        for (cap, k, c) in &t.bcons[q] {
            bp.add_constraint(setup(
                CapacityConstraint::with_converter(*cap, converter(*k, *c)),
                "CapacityConstraint",
            ));
        }
        ctx.add_bid_portfolio(bp);
    }
    let mut x = match ctx.translate() {
        Ok(x) => x,
        Err(e) => return Err(format!("translate: {e:?}")),
    };
    // Render the graph in the harness's line format.
    let g = &x.graph;
    let h = |v: f64| format!("{:016x}", v.to_bits());
    let mut lines = Vec::new();
    let group_line = |gid: kaki_bukit::exchange::graph::GroupId, lines: &mut Vec<String>| {
        let grp = setup(g.group(gid), "group");
        let mut s = match grp.kind() {
            kaki_bukit::exchange::graph::GroupKind::Request => format!("tg_rg {}", h(grp.qty())),
            kaki_bukit::exchange::graph::GroupKind::Supply => "tg_sg".to_string(),
        };
        s.push_str(&format!(" {}", grp.capacities().len()));
        for c in grp.capacities() {
            s.push_str(&format!(" {}", h(*c)));
        }
        lines.push(s);
        for n in grp.nodes() {
            let node = setup(g.node(*n), "node");
            let agent = match node.agent_id {
                Some(a) => a.0 as i64,
                None => -1,
            };
            lines.push(format!(
                "tg_node {} {} {} {}",
                h(node.qty),
                u8::from(node.exclusive),
                node.commod,
                agent
            ));
        }
    };
    for gid in g.request_groups() {
        group_line(*gid, &mut lines);
    }
    for gid in g.supply_groups() {
        group_line(*gid, &mut lines);
    }
    for (i, a) in g.arcs().iter().enumerate() {
        let id = kaki_bukit::exchange::graph::ArcId(i);
        let u = setup(g.node(a.unode()), "node");
        let v = setup(g.node(a.vnode()), "node");
        let mut s = format!(
            "tg_arc {} {} {} {} {} {}",
            a.unode().0,
            a.vnode().0,
            h(a.pref()),
            u8::from(a.exclusive()),
            h(a.excl_val()),
            h(u.pref(id))
        );
        for cs in [u.unit_capacities.get(&id), v.unit_capacities.get(&id)] {
            let cs: &[f64] = cs.map_or(&[], Vec::as_slice);
            s.push_str(&format!(" {}", cs.len()));
            for c in cs {
                s.push_str(&format!(" {}", h(*c)));
            }
        }
        lines.push(s);
    }
    let mut solver = GreedySolver::new();
    let obj = match solver.solve(&mut x.graph) {
        Ok(o) => o,
        Err(e) => return Err(format!("solve: {e:?}")),
    };
    let trades = match x.back_translate() {
        Ok(t) => t,
        Err(e) => return Err(format!("back_translate: {e:?}")),
    };
    let trades = trades
        .iter()
        .map(|t| {
            (
                t.request.portfolio,
                t.request.index,
                t.bid.portfolio,
                order[t.bid.portfolio][t.bid.index],
                t.amt.to_bits(),
            )
        })
        .collect();
    Ok(TPort {
        graph_lines: lines,
        trades,
        obj,
        rpqty,
    })
}

#[test]
fn translation_matches_libcyclus() {
    let cases = parse_trans();
    let mut n = 0;
    let mut identical = 0;
    let mut graph_lines = 0;
    let mut trades = 0;
    let mut nonidentity_order = 0;
    let mut creation_order_changes_trades = 0;
    let mut demo: Vec<(usize, bool)> = Vec::new();
    let mut fails: Vec<String> = Vec::new();
    for t in &cases {
        n += 1;
        assert!(!t.threw, "upstream threw on translation case {}", t.id);
        let creation: Vec<Vec<usize>> = t.bids.iter().map(|b| (0..b.len()).collect()).collect();
        let reordered = t.bidorder != creation;
        nonidentity_order += usize::from(reordered);
        let got = match port_translate(t, &t.bidorder) {
            Ok(g) => g,
            Err(e) => {
                fails.push(format!("case {}: port error {e}", t.id));
                continue;
            }
        };
        let rp_same = got
            .rpqty
            .iter()
            .zip(&t.rpqty)
            .all(|(a, b)| a.to_bits() == b.to_bits());
        let same = rp_same
            && got.graph_lines == t.graph_lines
            && got.trades == t.trades
            && Some(got.obj.to_bits()) == t.obj.map(f64::to_bits);
        if same {
            identical += 1;
            graph_lines += got.graph_lines.len();
            trades += got.trades.len();
        } else {
            let first = got
                .graph_lines
                .iter()
                .zip(&t.graph_lines)
                .find(|(a, b)| a != b)
                .map(|(a, b)| format!("port {a}\n  upst {b}"));
            fails.push(format!(
                "case {}: rpqty {rp_same} graph {} first {:?} trades {:?} / {:?} obj {:e}/{:?}",
                t.id,
                got.graph_lines == t.graph_lines,
                first,
                got.trades,
                t.trades,
                got.obj,
                t.obj
            ));
        }
        if reordered {
            match port_translate(t, &creation) {
                Ok(c) => {
                    let changed = c.trades != t.trades;
                    creation_order_changes_trades += usize::from(changed);
                    if t.id < 2 {
                        demo.push((t.id, changed));
                    }
                }
                Err(e) => fails.push(format!("case {}: creation-order port error {e}", t.id)),
            }
        }
    }
    println!(
        "translation cases {n}: identical {identical} (graph lines {graph_lines}, trades \
         {trades}); set order != creation order in {nonidentity_order}, and entering the \
         bids in creation order would change the trades in {creation_order_changes_trades}; \
         demo {demo:?}"
    );
    for f in fails.iter().take(10) {
        println!("  {f}");
    }
    assert!(fails.is_empty(), "{} translation cases differ", fails.len());
    assert_eq!((n, identical, graph_lines, trades), (1002, 1002, 21053, 2577));
    assert_eq!((nonidentity_order, creation_order_changes_trades), (821, 125));
    assert_eq!(demo, vec![(0, true)], "case 0: address order decides a tie");
}
