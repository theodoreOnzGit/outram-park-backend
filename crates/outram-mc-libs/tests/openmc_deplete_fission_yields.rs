//! SPDX-License-Identifier: AGPL-3.0-only
//! OpenMC's `tests/unit_tests/test_deplete_fission_yields.py` (v0.16.0,
//! gh:#2201), on [`outram_mc_libs::outrammc::deplete::helpers`].
//!
//! # Methodology
//!
//! The same yield data and calls as upstream, with upstream's expected values.
//! Upstream's helpers also create and unpack `openmc.lib` tallies; ours take
//! the tallied fractions and energies as numbers, so upstream's asserts on the
//! tally objects and its mocked tally arrays become those arguments. Its
//! `TypeError` case for `None` has no counterpart (the argument is an `f64`).
//!
//! # Results (2026-12-24)
//!
//! All cases pass, yields compared exactly.

use outram_mc_libs::outrammc::deplete::helpers::{averaged_yields, constant_yields, cutoff_weighted, cutoff_yields, CutoffYields, YieldTable};

type Set = Vec<(String, f64)>;

fn set(entries: &[(&str, f64)]) -> Set {
    entries.iter().map(|(p, y)| ((*p).to_owned(), *y)).collect()
}

fn table(sets: &[(f64, &[(&str, f64)])]) -> YieldTable {
    YieldTable { energies: sets.iter().map(|s| s.0).collect(), sets: sets.iter().map(|s| set(s.1)).collect() }
}

fn u235() -> YieldTable {
    table(&[
        (0.0253, &[("Xe135", 7.85e-4), ("Gd155", 4.08e-12), ("Sm149", 1.71e-12)]),
        (5.0e5, &[("Xe135", 7.85e-4), ("Gd155", 0.0), ("Sm149", 1.71e-12)]),
        (1.40e7, &[("Xe135", 4.54e-3), ("Gd155", 5.83e-8), ("Sm149", 0.0)]),
    ])
}

fn u238() -> YieldTable {
    table(&[(5.0e5, &[("Xe135", 1.12e-3), ("Gd155", 1.32e-12)])])
}

fn pu239() -> YieldTable {
    table(&[
        (5.0e5, &[("Xe135", 6.14e-3), ("Sm149", 9.429e-10), ("Gd155", 5.24e-9)]),
        (2.0e6, &[("Xe135", 6.15e-3), ("Sm149", 9.42e-10), ("Gd155", 5.29e-9)]),
    ])
}

#[test]
fn constant_helper() {
    for (input, taken) in [(0.0253, 0.0253), (0.01, 0.0253), (4e5, 5e5)] {
        let u5 = u235();
        let expected = u5.energies.iter().position(|e| *e == taken).map(|i| u5.sets[i].clone());
        assert_eq!(constant_yields(&u5, input), expected);
        assert_eq!(constant_yields(&u238(), input), Some(u238().sets[0].clone()));
        assert_eq!(constant_yields(&pu239(), input), Some(pu239().sets[0].clone()));
    }
}

fn cut(t: &YieldTable, cutoff: f64, thermal: f64, fast: f64) -> CutoffYields {
    match cutoff_yields(t, cutoff, thermal, fast) {
        Ok(y) => y,
        Err(e) => panic!("{e}"),
    }
}

fn constant(t: &YieldTable, i: usize) -> CutoffYields {
    CutoffYields::Constant(t.sets[i].clone())
}

fn split(t: &YieldTable, thermal: usize, fast: usize) -> CutoffYields {
    CutoffYields::Split { thermal: t.sets[thermal].clone(), fast: t.sets[fast].clone() }
}

#[test]
fn cutoff_construction() {
    let (u5, u8t, pu) = (u235(), u238(), pu239());
    // Upstream's defaults: cutoff 112 eV, thermal 0.0253 eV, fast 500 keV.
    let (cutoff, thermal, fast) = (112.0, 0.0253, 500.0e3);
    assert_eq!(cut(&u5, cutoff, thermal, fast), split(&u5, 0, 1));
    assert_eq!(cut(&u8t, cutoff, thermal, fast), constant(&u8t, 0));
    assert_eq!(cut(&pu, cutoff, thermal, fast), constant(&pu, 0));
    // 14 MeV yields.
    assert_eq!(cut(&u5, cutoff, thermal, 14e6), split(&u5, 0, 2));
    assert_eq!(cut(&u8t, cutoff, thermal, 14e6), constant(&u8t, 0));
    assert_eq!(cut(&pu, cutoff, thermal, 14e6), constant(&pu, 0));
    // Missing thermal yields take 0.0253; missing fast ones the epithermal.
    assert_eq!(cut(&u5, cutoff, 1.0, fast), split(&u5, 0, 1));
    assert_eq!(cut(&u5, cutoff, thermal, 1e4), split(&u5, 0, 1));
    // A higher cutoff: fast and "faster" yields.
    assert_eq!(cut(&u8t, 1e6, 5e5, 14e6), constant(&u8t, 0));
    assert_eq!(cut(&u5, 1e6, 5e5, 14e6), split(&u5, 1, 2));
    assert_eq!(cut(&pu, 1e6, 5e5, 14e6), split(&pu, 0, 1));
    // Very low and very high cutoffs.
    assert_eq!(cut(&u5, 0.002, 0.001, fast), constant(&u5, 0));
    assert_eq!(cut(&u8t, 0.002, 0.001, fast), constant(&u8t, 0));
    assert_eq!(cut(&pu, 0.002, 0.001, fast), constant(&pu, 0));
    assert_eq!(cut(&u5, 15e6, thermal, 17e6), constant(&u5, 2));
    assert_eq!(cut(&u8t, 15e6, thermal, 17e6), constant(&u8t, 0));
    assert_eq!(cut(&pu, 15e6, thermal, 17e6), constant(&pu, 1));
}

#[test]
fn cutoff_failure() {
    let u5 = u235();
    assert!(cutoff_yields(&u5, -1.0, 0.0253, 5e5).is_err());
    assert!(cutoff_yields(&u5, 112.0, -1.0, 5e5).is_err());
    assert!(cutoff_yields(&u5, 112.0, 0.0253, -1.0).is_err());
}

#[test]
fn cutoff_helper() {
    for thermal_fraction in [0.5, 0.2, 0.8] {
        let fast_fraction = 1.0 - thermal_fraction;
        for t in [u235(), pu239()] {
            // Neither table has 0.0253 eV or 14 MeV for both: nearest taken.
            let y = cut(&t, 1e6, 0.0253, 14e6);
            let CutoffYields::Split { thermal, fast } = &y else {
                panic!("expected a split: {y:?}");
            };
            let expected: Set = thermal
                .iter()
                .map(|(p, th)| {
                    let f = fast.iter().find(|x| &x.0 == p).map_or(0.0, |x| x.1);
                    (p.clone(), th * thermal_fraction + f * fast_fraction)
                })
                .collect();
            assert_eq!(cutoff_weighted(&y, thermal_fraction, fast_fraction), expected);
        }
        let u8t = u238();
        assert_eq!(cutoff_weighted(&cut(&u8t, 1e6, 0.0253, 14e6), thermal_fraction, fast_fraction), u8t.sets[0]);
    }
}

#[test]
fn averaged_helper() {
    for average in [0.01, 6e5, 15e6] {
        for t in [u235(), u238(), pu239()] {
            // Upstream's `interp_average_yields`.
            let e = &t.energies;
            let expected: Set = if average < e[0] {
                t.sets[0].clone()
            } else if average > e[e.len() - 1] {
                t.sets[e.len() - 1].clone()
            } else {
                let i = e.partition_point(|v| *v < average);
                let fraction = (average - e[i - 1]) / (e[i] - e[i - 1]);
                t.sets[i - 1]
                    .iter()
                    .map(|(p, low)| {
                        let high = t.sets[i].iter().find(|x| &x.0 == p).map_or(0.0, |x| x.1);
                        (p.clone(), low * (1.0 - fraction) + high * fraction)
                    })
                    .collect()
            };
            assert_eq!(averaged_yields(&t, average), Some(expected), "{average}");
        }
    }
}
