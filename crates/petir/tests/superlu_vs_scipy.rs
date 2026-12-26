// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.

//! `sparse::SuperLu` against SciPy 1.18.1's `spsolve` / `splu`, bit for bit
//! (gh:#2234).
//!
//! **Methodology.** `reference-data/superlu/make_reference.py` builds complex
//! systems shaped like CRAM's `A dt - theta I` (orders 1 to 250, some columns
//! feeding a third of the rows, one fully dense, one with full rows and
//! columns), solves them with SciPy with NumPy's SIMD off
//! and reference-order BLAS preloaded (`ref_blas.c`), and records the matrix,
//! `perm_c`, `perm_r` and the solution. Pass: both permutations equal and
//! every bit of every solution equal.
//!
//! **Results (2026-12-26):** 14 of 14 cases, 1220 complex unknowns, identical.
//! A stress run of 305 cases up to 2000 unknowns, made the same way and not
//! committed (18 MB), was also identical; its first pass found that
//! `sparse::colamd` takes its dense threshold as a fraction of `n`.

use petir::depletion::cram::Complex64;
use petir::sparse::SuperLu;

fn integers(line: &str) -> Vec<usize> {
    line.split_whitespace()
        .map(|t| match t.parse() {
            Ok(v) => v,
            Err(e) => panic!("bad integer {t} in the committed reference: {e}"),
        })
        .collect()
}

fn complexes(line: &str) -> Vec<Complex64> {
    let words: Vec<f64> = line
        .split_whitespace()
        .map(|t| match u64::from_str_radix(t, 16) {
            Ok(v) => f64::from_bits(v),
            Err(e) => panic!("bad word {t} in the committed reference: {e}"),
        })
        .collect();
    words
        .chunks(2)
        .map(|p| Complex64 { re: p[0], im: p[1] })
        .collect()
}

#[test]
fn superlu_matches_scipy_bit_for_bit() {
    let text = include_str!("../../../reference-data/superlu/spsolve_reference.txt");
    let mut lines = text.lines();
    let (mut cases, mut failed) = (0, Vec::new());
    while let Some(header) = lines.next() {
        let head = integers(header.trim_start_matches("case"));
        let (n, nnz) = (head[0], head[1]);
        let mut next = || match lines.next() {
            Some(l) => l,
            None => panic!("the committed reference ends inside a case"),
        };
        let col_ptr = integers(next());
        let row_idx = integers(next());
        let vals = complexes(next());
        let b = complexes(next());
        let perm_c = integers(next());
        let perm_r = integers(next());
        let want = complexes(next());
        assert_eq!(vals.len(), nnz);
        cases += 1;

        let lu = match SuperLu::new(&col_ptr, &row_idx, &vals) {
            Ok(lu) => lu,
            Err(e) => panic!("case n = {n}: factorisation failed: {e:?}"),
        };
        let x = match lu.solve(&b) {
            Ok(x) => x,
            Err(e) => panic!("case n = {n}: solve failed: {e:?}"),
        };
        let differ = x
            .iter()
            .zip(&want)
            .filter(|(a, b)| a.re.to_bits() != b.re.to_bits() || a.im.to_bits() != b.im.to_bits())
            .count();
        let pc = lu.perm_c() == perm_c.as_slice();
        let pr = lu.perm_r() == perm_r.as_slice();
        println!("n = {n:4} nnz = {nnz:6}: perm_c {pc}, perm_r {pr}, {differ} of {n} differ");
        if !pc || !pr || differ != 0 {
            failed.push(n);
        }
    }
    assert_eq!(cases, 14);
    assert!(
        failed.is_empty(),
        "cases that differ from SciPy: {failed:?}"
    );
}
