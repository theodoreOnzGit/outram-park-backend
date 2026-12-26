// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//
// PORTED from SuperLU as vendored in SciPy 1.18.1
// (scipy/sparse/linalg/_dsolve/SuperLU/SRC: zgssv.c, sp_preorder.c,
// sp_coletree.c, relax_snode.c, zgstrf.c, zsnode_dfs.c, zsnode_bmod.c,
// zpanel_dfs.c, zpanel_bmod.c, zcolumn_dfs.c, zcolumn_bmod.c, zpivotL.c,
// zpruneL.c, zcopy_to_ucol.c, zgstrs.c, dcomplex.c, sp_ienv.c).
//
// Copyright (c) 2003, The Regents of the University of California, through
// Lawrence Berkeley National Laboratory (subject to receipt of any required
// approvals from U.S. Dept. of Energy). All rights reserved.
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are met:
// (1) Redistributions of source code must retain the above copyright notice,
// this list of conditions and the following disclaimer. (2) Redistributions in
// binary form must reproduce the above copyright notice, this list of
// conditions and the following disclaimer in the documentation and/or other
// materials provided with the distribution. (3) Neither the name of Lawrence
// Berkeley National Laboratory, U.S. Dept. of Energy nor the names of its
// contributors may be used to endorse or promote products derived from this
// software without specific prior written permission.
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
// LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
// POSSIBILITY OF SUCH DAMAGE.

//! SuperLU's complex sparse LU, as `scipy.sparse.linalg.spsolve` and `splu`
//! run it: COLAMD column order, column elimination tree postorder, relaxed
//! supernodes, panel updates, partial pivoting with the diagonal preferred.
//!
//! It exists beside [`super::SparseLu`] (faer's elimination order) because
//! the depletion solve must take the same operations in the same order as
//! OpenMC's to give the same bits.
//!
//! # What "the same as SciPy" means here
//!
//! SciPy's SuperLU calls OpenBLAS for its dense blocks, and OpenBLAS picks a
//! kernel per CPU. This port does those blocks in **reference-BLAS (netlib)
//! order**, and the OpenMC run it is compared with preloads the same order
//! (`outram-mc-libs/verification_and_validation/superlu_port/ref_blas.c`).
//!
//! # Left out, and why it does not change a result
//!
//! * `zpanel_bmod`'s row-blocked branch (supernodes of 100 columns or more
//!   with over 200 rows below) reorders work across rows only; each element
//!   receives the same updates in the same order as in the 1-D branch.
//! * Fill-in memory expansion (`zmemory.c`): the arrays are `Vec`s here.
//!
//! COLAMD itself is [`super::colamd`] with SuperLU's knobs (dense rows and
//! columns above `10 sqrt(n)` entries, aggressive absorption).

use super::colamd::{self, Control};
use super::CscPattern;
use crate::depletion::cram::Complex64;
#[allow(unused_imports)]
use crate::real::Real;
use crate::{PetirError, Result};
use alloc::vec;
use alloc::vec::Vec;

const EMPTY: usize = usize::MAX;
/// `sp_ienv(1)`, `(2)` and `(3)`: panel size, relaxed supernode size and the
/// widest supernode.
const PANEL_SIZE: usize = 20;
const RELAX: usize = 10;
const MAXSUPER: usize = 200;

fn g<T: Copy>(v: &[T], i: usize) -> Result<T> {
    v.get(i).copied().ok_or(PetirError::Invalid)
}

fn put<T>(v: &mut [T], i: usize, value: T) -> Result<()> {
    match v.get_mut(i) {
        Some(slot) => {
            *slot = value;
            Ok(())
        }
        None => Err(PetirError::Invalid),
    }
}

fn add(a: Complex64, b: Complex64) -> Complex64 {
    Complex64 {
        re: a.re + b.re,
        im: a.im + b.im,
    }
}

/// `y -= x * l`.
fn sub_mul(y: &mut [Complex64], i: usize, x: Complex64, l: Complex64) -> Result<()> {
    let v = g(y, i)?.sub(x.mul(l));
    put(y, i, v)
}

/// `z_div` (dcomplex.c): Smith's division.
fn z_div(a: Complex64, b: Complex64) -> Complex64 {
    if b.re.abs() <= b.im.abs() {
        let ratio = b.re / b.im;
        let den = b.im * (1.0 + ratio * ratio);
        Complex64 {
            re: (a.re * ratio + a.im) / den,
            im: (a.im * ratio - a.re) / den,
        }
    } else {
        let ratio = b.im / b.re;
        let den = b.re * (1.0 + ratio * ratio);
        Complex64 {
            re: (a.re + a.im * ratio) / den,
            im: (a.im - a.re * ratio) / den,
        }
    }
}

const ZERO: Complex64 = Complex64 { re: 0.0, im: 0.0 };

/// Unit lower triangular solve of the `n x n` block at `lu[at..]` (leading
/// dimension `lda`) on `x`, in reference-BLAS column order.
fn trsv_unit_lower(lu: &[Complex64], at: usize, lda: usize, x: &mut [Complex64]) -> Result<()> {
    let n = x.len();
    for j in 0..n {
        let xj = g(x, j)?;
        if xj.re != 0.0 || xj.im != 0.0 {
            for i in j + 1..n {
                sub_mul(x, i, xj, g(lu, at + i + j * lda)?)?;
            }
        }
    }
    Ok(())
}

/// The column elimination tree (`sp_coletree`): `parent[j]`, with `nc` for a
/// root.
fn coletree(cols: &[(usize, usize)], rows: &[usize], nr: usize) -> Result<Vec<usize>> {
    let nc = cols.len();
    let mut firstcol = vec![nc; nr];
    for (col, &(beg, end)) in cols.iter().enumerate() {
        for p in beg..end {
            let row = g(rows, p)?;
            let least = g(&firstcol, row)?.min(col);
            put(&mut firstcol, row, least)?;
        }
    }
    let mut pp = vec![0usize; nc];
    let mut root = vec![0usize; nc];
    let mut parent = vec![nc; nc];
    // Disjoint-set find with path halving.
    let find = |i: usize, pp: &mut [usize]| -> Result<usize> {
        let mut i = i;
        let mut p = g(pp, i)?;
        let mut gp = g(pp, p)?;
        while gp != p {
            put(pp, i, gp)?;
            i = gp;
            p = g(pp, i)?;
            gp = g(pp, p)?;
        }
        Ok(p)
    };
    for (col, &(beg, end)) in cols.iter().enumerate() {
        let mut cset = col;
        put(&mut pp, col, col)?;
        put(&mut root, cset, col)?;
        for p in beg..end {
            let row = g(&firstcol, g(rows, p)?)?;
            if row >= col {
                continue;
            }
            let rset = find(row, &mut pp)?;
            let rroot = g(&root, rset)?;
            if rroot != col {
                put(&mut parent, rroot, col)?;
                put(&mut pp, cset, rset)?;
                cset = rset;
                put(&mut root, cset, col)?;
            }
        }
    }
    Ok(parent)
}

/// `TreePostorder`: `post[v]` for `v` in `0..=n` (`n` is the virtual root),
/// children visited in increasing order.
fn postorder(parent: &[usize]) -> Result<Vec<usize>> {
    let n = parent.len();
    let mut first_kid = vec![EMPTY; n + 1];
    let mut next_kid = vec![EMPTY; n + 1];
    for v in (0..n).rev() {
        let dad = g(parent, v)?;
        put(&mut next_kid, v, g(&first_kid, dad)?)?;
        put(&mut first_kid, dad, v)?;
    }
    let mut post = vec![0usize; n + 1];
    let mut postnum = 0usize;
    // Depth first from the virtual root, without recursion.
    let mut stack: Vec<(usize, usize)> = vec![(n, g(&first_kid, n)?)];
    while let Some((v, kid)) = stack.pop() {
        if kid == EMPTY {
            put(&mut post, v, postnum)?;
            postnum += 1;
        } else {
            stack.push((v, g(&next_kid, kid)?));
            stack.push((kid, g(&first_kid, kid)?));
        }
    }
    Ok(post)
}

/// `relax_snode`: `relax_end[first] = last` for each leaf subtree with fewer
/// than [`RELAX`] descendants.
fn relax_snode(etree: &[usize]) -> Result<Vec<usize>> {
    let n = etree.len();
    let mut relax_end = vec![EMPTY; n];
    let mut descendants = vec![0usize; n + 1];
    for j in 0..n {
        let parent = g(etree, j)?;
        if parent != n {
            let d = g(&descendants, parent)? + g(&descendants, j)? + 1;
            put(&mut descendants, parent, d)?;
        }
    }
    let mut j = 0;
    while j < n {
        let start = j;
        let mut parent = g(etree, j)?;
        while parent != n && g(&descendants, parent)? < RELAX {
            j = parent;
            parent = g(etree, j)?;
        }
        put(&mut relax_end, start, j)?;
        j += 1;
        while j < n && g(&descendants, j)? != 0 {
            j += 1;
        }
    }
    Ok(relax_end)
}

/// A factorisation `Pr A Pc = L U`, reusable across right-hand sides
/// (`scipy.sparse.linalg.splu(A)`).
#[derive(Debug, Clone, PartialEq)]
pub struct SuperLu {
    n: usize,
    perm_c: Vec<usize>,
    perm_r: Vec<usize>,
    /// First column of each supernode, with `n` appended.
    xsup: Vec<usize>,
    lsub: Vec<usize>,
    xlsub: Vec<usize>,
    lusup: Vec<Complex64>,
    xlusup: Vec<usize>,
    ucol: Vec<Complex64>,
    usub: Vec<usize>,
    xusub: Vec<usize>,
}

/// The working state of `zgstrf`.
struct Factor {
    m: usize,
    perm_r: Vec<usize>,
    iperm_c: Vec<usize>,
    xsup: Vec<usize>,
    supno: Vec<usize>,
    lsub: Vec<usize>,
    xlsub: Vec<usize>,
    lusup: Vec<Complex64>,
    xlusup: Vec<usize>,
    ucol: Vec<Complex64>,
    usub: Vec<usize>,
    xusub: Vec<usize>,
    xprune: Vec<usize>,
    /// Three marker rows of length `m`: DFS, panel and column.
    marker: Vec<usize>,
    parent: Vec<usize>,
    xplore: Vec<usize>,
    segrep: Vec<usize>,
    repfnz: Vec<usize>,
    panel_lsub: Vec<usize>,
    dense: Vec<Complex64>,
}

impl Factor {
    fn set_lsub(&mut self, at: usize, row: usize) {
        if at >= self.lsub.len() {
            self.lsub.resize(at + 1, 0);
        }
        if let Some(slot) = self.lsub.get_mut(at) {
            *slot = row;
        }
    }

    /// `zsnode_dfs`: the row structure of the relaxed supernode
    /// `jcol..=kcol`.
    fn snode_dfs(&mut self, jcol: usize, kcol: usize, a: &Permuted) -> Result<()> {
        let nsuper = g(&self.supno, jcol)?.wrapping_add(1);
        put(&mut self.supno, jcol, nsuper)?;
        let start = g(&self.xlsub, jcol)?;
        let mut nextl = start;
        for i in jcol..=kcol {
            let (beg, end) = g(&a.cols, i)?;
            for k in beg..end {
                let krow = g(&a.rows, k)?;
                if g(&self.marker, krow)? != kcol {
                    put(&mut self.marker, krow, kcol)?;
                    self.set_lsub(nextl, krow);
                    nextl += 1;
                }
            }
            put(&mut self.supno, i, nsuper)?;
        }
        if jcol < kcol {
            // A second copy of the subscripts, for pruning.
            let mut ito = nextl;
            for ifrom in start..nextl {
                let row = g(&self.lsub, ifrom)?;
                self.set_lsub(ito, row);
                ito += 1;
            }
            for i in jcol + 1..=kcol {
                put(&mut self.xlsub, i, nextl)?;
            }
            nextl = ito;
        }
        put(&mut self.xsup, nsuper + 1, kcol + 1)?;
        put(&mut self.supno, kcol + 1, nsuper)?;
        put(&mut self.xprune, kcol, nextl)?;
        put(&mut self.xlsub, kcol + 1, nextl)
    }

    /// `zsnode_bmod`: column `jcol` of a relaxed supernode starting at
    /// `fsupc`.
    fn snode_bmod(&mut self, jcol: usize, fsupc: usize) -> Result<()> {
        let mut nextlu = g(&self.xlusup, jcol)?;
        let (lbeg, lend) = (g(&self.xlsub, fsupc)?, g(&self.xlsub, fsupc + 1)?);
        for isub in lbeg..lend {
            let irow = g(&self.lsub, isub)?;
            let v = g(&self.dense, irow)?;
            self.set_lusup(nextlu, v);
            put(&mut self.dense, irow, ZERO)?;
            nextlu += 1;
        }
        put(&mut self.xlusup, jcol + 1, nextlu)?;
        if fsupc < jcol {
            let luptr = g(&self.xlusup, fsupc)?;
            let nsupr = lend - lbeg;
            let ufirst = g(&self.xlusup, jcol)?;
            self.update_column(luptr, nsupr, jcol - fsupc, nsupr - (jcol - fsupc), ufirst)?;
        }
        Ok(())
    }

    fn set_lusup(&mut self, at: usize, v: Complex64) {
        if at >= self.lusup.len() {
            self.lusup.resize(at + 1, ZERO);
        }
        if let Some(slot) = self.lusup.get_mut(at) {
            *slot = v;
        }
    }

    /// The within-supernode update of the column stored at `ufirst`: a unit
    /// triangular solve with the `nsupc` columns at `luptr`, then
    /// `y := y - A x` on the `nrow` entries below.
    fn update_column(
        &mut self,
        luptr: usize,
        lda: usize,
        nsupc: usize,
        nrow: usize,
        ufirst: usize,
    ) -> Result<()> {
        let (lu, rest) = self
            .lusup
            .split_at_mut_checked(ufirst)
            .ok_or(PetirError::Invalid)?;
        let x = rest.get_mut(..nsupc + nrow).ok_or(PetirError::Invalid)?;
        let (top, below) = x.split_at_mut_checked(nsupc).ok_or(PetirError::Invalid)?;
        trsv_unit_lower(lu, luptr, lda, top)?;
        for j in 0..nsupc {
            let xj = g(top, j)?;
            for i in 0..nrow {
                sub_mul(below, i, xj, g(lu, luptr + nsupc + i + j * lda)?)?;
            }
        }
        Ok(())
    }

    /// One `U`-segment update of the dense column at `dense[at..]`
    /// (the body shared by `zpanel_bmod` and `zcolumn_bmod`): the supernode
    /// rows start at `lptr`, its values at `luptr` (leading dimension
    /// `nsupr`), the segment ends at column `nsupc - 1` and is `segsze` long.
    #[allow(clippy::too_many_arguments)]
    fn segment_update(
        &mut self,
        at: usize,
        lptr: usize,
        luptr: usize,
        nsupr: usize,
        nsupc: usize,
        nrow: usize,
        segsze: usize,
    ) -> Result<()> {
        let dense = self
            .dense
            .get_mut(at..at + self.m)
            .ok_or(PetirError::Invalid)?;
        let (lsub, lu) = (&self.lsub, &self.lusup);
        let krep_ind = lptr + nsupc - 1;
        let below = lptr + nsupc;
        let col = |c: usize| luptr + c * nsupr + nsupc;
        match segsze {
            1 => {
                let ukj = g(dense, g(lsub, krep_ind)?)?;
                for i in 0..nrow {
                    let irow = g(lsub, below + i)?;
                    sub_mul(dense, irow, ukj, g(lu, col(nsupc - 1) + i)?)?;
                }
            }
            2 | 3 => {
                let mut ukj = g(dense, g(lsub, krep_ind)?)?;
                let mut ukj1 = g(dense, g(lsub, krep_ind - 1)?)?;
                // (row krep, column krep-1) of the triangle.
                let tri = |r: usize, c: usize| luptr + c * nsupr + r;
                let mut ukj2 = ZERO;
                if segsze == 3 {
                    ukj2 = g(dense, g(lsub, krep_ind - 2)?)?;
                    ukj1 = ukj1.sub(ukj2.mul(g(lu, tri(nsupc - 2, nsupc - 3))?));
                    let t = add(
                        ukj1.mul(g(lu, tri(nsupc - 1, nsupc - 2))?),
                        ukj2.mul(g(lu, tri(nsupc - 1, nsupc - 3))?),
                    );
                    ukj = ukj.sub(t);
                    put(dense, g(lsub, krep_ind - 1)?, ukj1)?;
                } else {
                    ukj = ukj.sub(ukj1.mul(g(lu, tri(nsupc - 1, nsupc - 2))?));
                }
                put(dense, g(lsub, krep_ind)?, ukj)?;
                for i in 0..nrow {
                    let irow = g(lsub, below + i)?;
                    let mut t = add(
                        ukj.mul(g(lu, col(nsupc - 1) + i)?),
                        ukj1.mul(g(lu, col(nsupc - 2) + i)?),
                    );
                    if segsze == 3 {
                        t = add(t, ukj2.mul(g(lu, col(nsupc - 3) + i)?));
                    }
                    let v = g(dense, irow)?.sub(t);
                    put(dense, irow, v)?;
                }
            }
            _ => {
                let no_zeros = nsupc - segsze;
                let first = lptr + no_zeros;
                let mut x = Vec::with_capacity(segsze);
                for i in 0..segsze {
                    x.push(g(dense, g(lsub, first + i)?)?);
                }
                let block = luptr + nsupr * no_zeros + no_zeros;
                trsv_unit_lower(lu, block, nsupr, &mut x)?;
                let mut y = vec![ZERO; nrow];
                for (j, &xj) in x.iter().enumerate() {
                    for (i, yi) in y.iter_mut().enumerate() {
                        *yi = add(*yi, xj.mul(g(lu, block + segsze + i + j * nsupr)?));
                    }
                }
                for (i, &xi) in x.iter().enumerate() {
                    put(dense, g(lsub, first + i)?, xi)?;
                }
                for (i, &yi) in y.iter().enumerate() {
                    let irow = g(lsub, first + segsze + i)?;
                    let v = g(dense, irow)?.sub(yi);
                    put(dense, irow, v)?;
                }
            }
        }
        Ok(())
    }

    /// Representative (last column) of the supernode holding pivoted row
    /// position `kperm`.
    fn krep(&self, kperm: usize) -> Result<usize> {
        Ok(g(&self.xsup, g(&self.supno, kperm)? + 1)? - 1)
    }

    /// The depth-first search from the `U` entry at pivot position `kperm`,
    /// shared by `zpanel_dfs` and `zcolumn_dfs`. `mark` is the marker row's
    /// offset, `stamp` the column; unpivoted rows go to `found` (each with its
    /// marker before this visit), and every finished representative to
    /// `done`, in order.
    fn dfs(
        &mut self,
        kperm: usize,
        repfnz_at: usize,
        mark: usize,
        stamp: usize,
        found: &mut Vec<(usize, usize)>,
        done: &mut Vec<usize>,
    ) -> Result<()> {
        let mut krep = self.krep(kperm)?;
        let myfnz = g(&self.repfnz, repfnz_at + krep)?;
        if myfnz != EMPTY {
            if myfnz > kperm {
                put(&mut self.repfnz, repfnz_at + krep, kperm)?;
            }
            return Ok(());
        }
        put(&mut self.parent, krep, EMPTY)?;
        put(&mut self.repfnz, repfnz_at + krep, kperm)?;
        let mut xdfs = g(&self.xlsub, krep)?;
        let mut maxdfs = g(&self.xprune, krep)?;
        loop {
            while xdfs < maxdfs {
                let kchild = g(&self.lsub, xdfs)?;
                xdfs += 1;
                let before = g(&self.marker, mark + kchild)?;
                if before == stamp {
                    continue;
                }
                put(&mut self.marker, mark + kchild, stamp)?;
                let chperm = g(&self.perm_r, kchild)?;
                if chperm == EMPTY {
                    found.push((kchild, before));
                    continue;
                }
                let chrep = self.krep(chperm)?;
                let myfnz = g(&self.repfnz, repfnz_at + chrep)?;
                if myfnz != EMPTY {
                    if myfnz > chperm {
                        put(&mut self.repfnz, repfnz_at + chrep, chperm)?;
                    }
                } else {
                    put(&mut self.xplore, krep, xdfs)?;
                    let oldrep = krep;
                    krep = chrep;
                    put(&mut self.parent, krep, oldrep)?;
                    put(&mut self.repfnz, repfnz_at + krep, chperm)?;
                    xdfs = g(&self.xlsub, krep)?;
                    maxdfs = g(&self.xprune, krep)?;
                }
            }
            done.push(krep);
            let kpar = g(&self.parent, krep)?;
            if kpar == EMPTY {
                return Ok(());
            }
            krep = kpar;
            xdfs = g(&self.xplore, krep)?;
            maxdfs = g(&self.xprune, krep)?;
        }
    }

    /// `zpanel_dfs`: the symbolic step for the panel `jcol..jcol+w`; returns
    /// the number of segments.
    fn panel_dfs(&mut self, w: usize, jcol: usize, a: &Permuted) -> Result<usize> {
        let m = self.m;
        let mut nseg = 0usize;
        let (mut found, mut done) = (Vec::new(), Vec::new());
        for jj in jcol..jcol + w {
            let base = (jj - jcol) * m;
            let mut nextl = base;
            let (beg, end) = g(&a.cols, jj)?;
            for k in beg..end {
                let krow = g(&a.rows, k)?;
                put(&mut self.dense, base + krow, g(&a.vals, k)?)?;
                if g(&self.marker, krow)? == jj {
                    continue;
                }
                put(&mut self.marker, krow, jj)?;
                let kperm = g(&self.perm_r, krow)?;
                found.clear();
                done.clear();
                if kperm == EMPTY {
                    found.push((krow, EMPTY));
                } else {
                    self.dfs(kperm, base, 0, jj, &mut found, &mut done)?;
                }
                for &(row, _) in &found {
                    put(&mut self.panel_lsub, nextl, row)?;
                    nextl += 1;
                }
                for &krep in &done {
                    let first = g(&self.marker, m + krep)?;
                    if first == EMPTY || first < jcol {
                        put(&mut self.segrep, nseg, krep)?;
                        nseg += 1;
                        put(&mut self.marker, m + krep, jj)?;
                    }
                }
            }
        }
        Ok(nseg)
    }

    /// `zpanel_bmod` (1-D branch).
    fn panel_bmod(&mut self, w: usize, jcol: usize, nseg: usize) -> Result<()> {
        let m = self.m;
        for ksub in (0..nseg).rev() {
            let krep = g(&self.segrep, ksub)?;
            let fsupc = g(&self.xsup, g(&self.supno, krep)?)?;
            let nsupc = krep - fsupc + 1;
            let nsupr = g(&self.xlsub, fsupc + 1)? - g(&self.xlsub, fsupc)?;
            let lptr = g(&self.xlsub, fsupc)?;
            let luptr = g(&self.xlusup, fsupc)?;
            for jj in jcol..jcol + w {
                let base = (jj - jcol) * m;
                let kfnz = g(&self.repfnz, base + krep)?;
                if kfnz == EMPTY {
                    continue;
                }
                self.segment_update(
                    base,
                    lptr,
                    luptr,
                    nsupr,
                    nsupc,
                    nsupr - nsupc,
                    krep - kfnz + 1,
                )?;
            }
        }
        Ok(())
    }

    /// `zcolumn_dfs`: the symbolic step for column `jcol`, extending `segrep`
    /// from `nseg`; returns the new count.
    fn column_dfs(&mut self, jcol: usize, panel_at: usize, mut nseg: usize) -> Result<usize> {
        let m = self.m;
        let jcolm1 = jcol.wrapping_sub(1);
        let mut nsuper = g(&self.supno, jcol)?;
        let mut jsuper = true;
        let start = g(&self.xlsub, jcol)?;
        let mut nextl = start;
        let (mut found, mut done) = (Vec::new(), Vec::new());
        let mut k = panel_at;
        while k < self.panel_lsub.len() && g(&self.panel_lsub, k)? != EMPTY {
            let krow = g(&self.panel_lsub, k)?;
            put(&mut self.panel_lsub, k, EMPTY)?;
            k += 1;
            let kmark = g(&self.marker, 2 * m + krow)?;
            if kmark == jcol {
                continue;
            }
            put(&mut self.marker, 2 * m + krow, jcol)?;
            let kperm = g(&self.perm_r, krow)?;
            if kperm == EMPTY {
                self.set_lsub(nextl, krow);
                nextl += 1;
                if kmark != jcolm1 {
                    jsuper = false;
                }
                continue;
            }
            found.clear();
            done.clear();
            self.dfs(kperm, panel_at, 2 * m, jcol, &mut found, &mut done)?;
            // The supernode test needs each row's mark from before this
            // column's search.
            for &(row, before) in &found {
                self.set_lsub(nextl, row);
                nextl += 1;
                if before != jcolm1 {
                    jsuper = false;
                }
            }
            for &krep in &done {
                put(&mut self.segrep, nseg, krep)?;
                nseg += 1;
            }
        }
        if jcol == 0 {
            nsuper = 0;
            put(&mut self.supno, 0, 0)?;
        } else {
            let fsupc = g(&self.xsup, nsuper)?;
            let jptr = g(&self.xlsub, jcol)?;
            let jm1ptr = g(&self.xlsub, jcolm1)?;
            if nextl - jptr + 1 != jptr - jm1ptr {
                jsuper = false;
            }
            if jcol - fsupc >= MAXSUPER {
                jsuper = false;
            }
            if !jsuper {
                // Drop the previous supernode's interior subscripts.
                if fsupc + 1 < jcolm1 {
                    let mut ito = g(&self.xlsub, fsupc + 1)?;
                    put(&mut self.xlsub, jcolm1, ito)?;
                    let istop = ito + jptr - jm1ptr;
                    put(&mut self.xprune, jcolm1, istop)?;
                    put(&mut self.xlsub, jcol, istop)?;
                    for ifrom in jm1ptr..nextl {
                        let row = g(&self.lsub, ifrom)?;
                        self.set_lsub(ito, row);
                        ito += 1;
                    }
                    nextl = ito;
                }
                nsuper += 1;
                put(&mut self.supno, jcol, nsuper)?;
            }
        }
        put(&mut self.xsup, nsuper + 1, jcol + 1)?;
        put(&mut self.supno, jcol + 1, nsuper)?;
        put(&mut self.xprune, jcol, nextl)?;
        put(&mut self.xlsub, jcol + 1, nextl)?;
        Ok(nseg)
    }

    /// `zcolumn_bmod` for the segments `segrep[first..nseg]`.
    fn column_bmod(
        &mut self,
        jcol: usize,
        first: usize,
        nseg: usize,
        at: usize,
        fpanelc: usize,
    ) -> Result<()> {
        let jsupno = g(&self.supno, jcol)?;
        for ksub in (first..nseg).rev() {
            let krep = g(&self.segrep, ksub)?;
            let ksupno = g(&self.supno, krep)?;
            if jsupno == ksupno {
                continue;
            }
            let fsupc = g(&self.xsup, ksupno)?;
            let fst_col = fsupc.max(fpanelc);
            let d_fsupc = fst_col - fsupc;
            let luptr = g(&self.xlusup, fst_col)? + d_fsupc;
            let lptr = g(&self.xlsub, fsupc)? + d_fsupc;
            let kfnz = g(&self.repfnz, at + krep)?.max(fpanelc);
            let segsze = krep + 1 - kfnz;
            let nsupc = krep + 1 - fst_col;
            let nsupr = g(&self.xlsub, fsupc + 1)? - g(&self.xlsub, fsupc)?;
            self.segment_update(
                at,
                lptr,
                luptr,
                nsupr,
                nsupc,
                nsupr - d_fsupc - nsupc,
                segsze,
            )?;
        }
        // Gather the column into its supernode's storage.
        let mut nextlu = g(&self.xlusup, jcol)?;
        let fsupc = g(&self.xsup, jsupno)?;
        let (lbeg, lend) = (g(&self.xlsub, fsupc)?, g(&self.xlsub, fsupc + 1)?);
        for isub in lbeg..lend {
            let irow = g(&self.lsub, isub)?;
            let v = g(&self.dense, at + irow)?;
            self.set_lusup(nextlu, v);
            put(&mut self.dense, at + irow, ZERO)?;
            nextlu += 1;
        }
        put(&mut self.xlusup, jcol + 1, nextlu)?;
        let fst_col = fsupc.max(fpanelc);
        if fst_col < jcol {
            let d_fsupc = fst_col - fsupc;
            let luptr = g(&self.xlusup, fst_col)? + d_fsupc;
            let nsupr = lend - lbeg;
            let nsupc = jcol - fst_col;
            let ufirst = g(&self.xlusup, jcol)? + d_fsupc;
            self.update_column(luptr, nsupr, nsupc, nsupr - d_fsupc - nsupc, ufirst)?;
        }
        Ok(())
    }

    /// `zcopy_to_ucol`: move column `jcol`'s `U` entries out of the dense
    /// column.
    fn copy_to_ucol(&mut self, jcol: usize, nseg: usize, at: usize) -> Result<()> {
        let jsupno = g(&self.supno, jcol)?;
        for ksub in (0..nseg).rev() {
            let krep = g(&self.segrep, ksub)?;
            let ksupno = g(&self.supno, krep)?;
            if ksupno == jsupno {
                continue;
            }
            let kfnz = g(&self.repfnz, at + krep)?;
            if kfnz == EMPTY {
                continue;
            }
            let fsupc = g(&self.xsup, ksupno)?;
            let first = g(&self.xlsub, fsupc)? + kfnz - fsupc;
            for isub in first..first + (krep + 1 - kfnz) {
                let irow = g(&self.lsub, isub)?;
                self.usub.push(g(&self.perm_r, irow)?);
                self.ucol.push(g(&self.dense, at + irow)?);
                put(&mut self.dense, at + irow, ZERO)?;
            }
        }
        let end = self.ucol.len();
        put(&mut self.xusub, jcol + 1, end)
    }

    /// `zpivotL` with threshold 1: the largest `|re| + |im|`, the diagonal if
    /// it ties. Returns the pivot row.
    fn pivot(&mut self, jcol: usize) -> Result<usize> {
        let fsupc = g(&self.xsup, g(&self.supno, jcol)?)?;
        let nsupc = jcol - fsupc;
        let lptr = g(&self.xlsub, fsupc)?;
        let nsupr = g(&self.xlsub, fsupc + 1)? - lptr;
        let sup = g(&self.xlusup, fsupc)?;
        let col = g(&self.xlusup, jcol)?;
        let diagind = g(&self.iperm_c, jcol)?;
        let abs1 = |v: Complex64| v.re.abs() + v.im.abs();
        let mut pivmax = 0.0;
        let mut pivptr = nsupc;
        let mut diag = None;
        for isub in nsupc..nsupr {
            let r = abs1(g(&self.lusup, col + isub)?);
            if r > pivmax {
                pivmax = r;
                pivptr = isub;
            }
            if g(&self.lsub, lptr + isub)? == diagind {
                diag = Some(isub);
            }
        }
        if pivmax == 0.0 {
            return Err(PetirError::Singular { col: jcol });
        }
        if let Some(d) = diag {
            let r = abs1(g(&self.lusup, col + d)?);
            if r != 0.0 && r >= pivmax {
                pivptr = d;
            }
        }
        let pivrow = g(&self.lsub, lptr + pivptr)?;
        put(&mut self.perm_r, pivrow, jcol)?;
        if pivptr != nsupc {
            self.lsub.swap(lptr + pivptr, lptr + nsupc);
            for icol in 0..=nsupc {
                self.lusup
                    .swap(sup + pivptr + icol * nsupr, sup + nsupc + icol * nsupr);
            }
        }
        let one = Complex64 { re: 1.0, im: 0.0 };
        let inv = z_div(one, g(&self.lusup, col + nsupc)?);
        for k in nsupc + 1..nsupr {
            let v = g(&self.lusup, col + k)?.mul(inv);
            put(&mut self.lusup, col + k, v)?;
        }
        Ok(pivrow)
    }

    /// `zpruneL`: shorten the adjacency of the supernodes column `jcol`
    /// touched, using symmetry about the new pivot.
    fn prune(&mut self, jcol: usize, pivrow: usize, nseg: usize, at: usize) -> Result<()> {
        let jsupno = g(&self.supno, jcol)?;
        for i in 0..nseg {
            let irep = g(&self.segrep, i)?;
            if g(&self.repfnz, at + irep)? == EMPTY {
                continue;
            }
            if g(&self.supno, irep)? == g(&self.supno, irep + 1)? {
                continue;
            }
            if g(&self.supno, irep)? == jsupno {
                continue;
            }
            if g(&self.xprune, irep)? < g(&self.xlsub, irep + 1)? {
                continue;
            }
            let mut kmin = g(&self.xlsub, irep)?;
            let mut kmax = g(&self.xlsub, irep + 1)?;
            let mut found = false;
            for krow in kmin..kmax {
                if g(&self.lsub, krow)? == pivrow {
                    found = true;
                    break;
                }
            }
            if !found {
                continue;
            }
            // `kmax` is one past the last entry here.
            let movnum = irep == g(&self.xsup, g(&self.supno, irep)?)?;
            while kmin < kmax {
                if g(&self.perm_r, g(&self.lsub, kmax - 1)?)? == EMPTY {
                    kmax -= 1;
                } else if g(&self.perm_r, g(&self.lsub, kmin)?)? != EMPTY {
                    kmin += 1;
                } else {
                    self.lsub.swap(kmin, kmax - 1);
                    if movnum {
                        let base = g(&self.xlsub, irep)?;
                        let lu = g(&self.xlusup, irep)?;
                        self.lusup.swap(lu + (kmin - base), lu + (kmax - 1 - base));
                    }
                    kmin += 1;
                    kmax -= 1;
                }
            }
            put(&mut self.xprune, irep, kmin)?;
        }
        Ok(())
    }
}

/// `A Pc`: each column as a range of `rows` / `vals`.
struct Permuted {
    cols: Vec<(usize, usize)>,
    rows: Vec<usize>,
    vals: Vec<Complex64>,
}

impl SuperLu {
    /// Factorise the square CSC matrix `(col_ptr, row_idx, vals)`, rows
    /// sorted within each column and no stored zeros (as SciPy passes it).
    ///
    /// # Errors
    /// [`PetirError::Invalid`] for malformed input,
    /// [`PetirError::Singular`] for a zero pivot column.
    pub fn new(col_ptr: &[usize], row_idx: &[usize], vals: &[Complex64]) -> Result<Self> {
        let n = col_ptr.len().checked_sub(1).ok_or(PetirError::Invalid)?;
        let nnz = g(col_ptr, n)?;
        if nnz != row_idx.len() || nnz != vals.len() || row_idx.iter().any(|&r| r >= n) {
            return Err(PetirError::Invalid);
        }

        // get_colamd: perm_c[p[i]] = i.
        // SuperLU's knobs call a row or column dense above
        // `max(16, 10 sqrt(n))` entries; `colamd` takes the threshold as a
        // fraction of `n`.
        let alpha = if n == 0 {
            0.0
        } else {
            (Real::floor(10.0 * Real::sqrt(n as f64)) + 0.5) / n as f64
        };
        let control = Control {
            dense_row: alpha,
            dense_col: alpha,
            aggressive: true,
        };
        let pattern = CscPattern {
            nrows: n,
            ncols: n,
            col_ptr,
            row_idx,
        };
        let (_, mut perm_c) = colamd::order_vec(pattern, control)?;

        // sp_preorder: permute the columns, then postorder their etree.
        let mut cols = vec![(0usize, 0usize); n];
        for i in 0..n {
            put(
                &mut cols,
                g(&perm_c, i)?,
                (g(col_ptr, i)?, g(col_ptr, i + 1)?),
            )?;
        }
        let etree = coletree(&cols, row_idx, n)?;
        let post = postorder(&etree)?;
        let mut tree = vec![n; n];
        let mut ordered = vec![(0usize, 0usize); n];
        for i in 0..n {
            let at = g(&post, i)?;
            put(&mut tree, at, g(&post, g(&etree, i)?)?)?;
            put(&mut ordered, at, g(&cols, i)?)?;
        }
        for p in perm_c.iter_mut() {
            *p = g(&post, *p)?;
        }

        let a = Permuted {
            cols: ordered.clone(),
            rows: row_idx.to_vec(),
            vals: vals.to_vec(),
        };
        let mut iperm_c = vec![0usize; n];
        for k in 0..n {
            put(&mut iperm_c, g(&perm_c, k)?, k)?;
        }
        let relax_end = relax_snode(&tree)?;
        let mut f = Factor {
            m: n,
            perm_r: vec![EMPTY; n],
            iperm_c,
            xsup: vec![0; n + 2],
            supno: vec![0; n + 1],
            lsub: Vec::new(),
            xlsub: vec![0; n + 1],
            lusup: Vec::new(),
            xlusup: vec![0; n + 1],
            ucol: Vec::new(),
            usub: Vec::new(),
            xusub: vec![0; n + 1],
            xprune: vec![0; n],
            marker: vec![EMPTY; 3 * n],
            parent: vec![0; n],
            xplore: vec![0; n],
            segrep: vec![0; n],
            repfnz: vec![EMPTY; n * PANEL_SIZE],
            panel_lsub: vec![EMPTY; n * PANEL_SIZE],
            dense: vec![ZERO; n * PANEL_SIZE],
        };
        // supno[0] = -1: the first supernode becomes 0.
        put(&mut f.supno, 0, EMPTY)?;

        let mut jcol = 0;
        while jcol < n {
            let kcol = g(&relax_end, jcol)?;
            if kcol != EMPTY {
                f.snode_dfs(jcol, kcol, &a)?;
                let fsupc = g(&f.xsup, g(&f.supno, jcol)?)?;
                for icol in jcol..=kcol {
                    let end = f.ucol.len();
                    put(&mut f.xusub, icol + 1, end)?;
                    let (beg, stop) = g(&a.cols, icol)?;
                    for k in beg..stop {
                        put(&mut f.dense, g(&a.rows, k)?, g(&a.vals, k)?)?;
                    }
                    f.snode_bmod(icol, fsupc)?;
                    f.pivot(icol)?;
                }
                jcol = kcol + 1;
            } else {
                let mut w = PANEL_SIZE;
                let limit = (jcol + w).min(n);
                let mut k = jcol + 1;
                while k < limit && g(&relax_end, k)? == EMPTY {
                    k += 1;
                }
                if k < limit {
                    w = k - jcol;
                }
                if k == n {
                    w = n - jcol;
                }
                let nseg1 = f.panel_dfs(w, jcol, &a)?;
                f.panel_bmod(w, jcol, nseg1)?;
                for jj in jcol..jcol + w {
                    let at = (jj - jcol) * n;
                    let nseg = f.column_dfs(jj, at, nseg1)?;
                    f.column_bmod(jj, nseg1, nseg, at, jcol)?;
                    f.copy_to_ucol(jj, nseg, at)?;
                    let pivrow = f.pivot(jj)?;
                    f.prune(jj, pivrow, nseg, at)?;
                    // resetrep_col
                    for i in 0..nseg {
                        let rep = g(&f.segrep, i)?;
                        put(&mut f.repfnz, at + rep, EMPTY)?;
                    }
                }
                jcol += w;
            }
        }

        let nsupers = if n == 0 { 0 } else { g(&f.supno, n)? + 1 };
        let mut xsup = f.xsup.get(..=nsupers).ok_or(PetirError::Invalid)?.to_vec();
        put(&mut xsup, nsupers, n)?;
        Ok(Self {
            n,
            perm_c,
            perm_r: f.perm_r,
            xsup,
            lsub: f.lsub,
            xlsub: f.xlsub,
            lusup: f.lusup,
            xlusup: f.xlusup,
            ucol: f.ucol,
            usub: f.usub,
            xusub: f.xusub,
        })
    }

    /// The order of the matrix.
    pub fn dim(&self) -> usize {
        self.n
    }

    /// SciPy's `SuperLU.perm_c`: column `j` of `A` is column `perm_c[j]` of
    /// `Pr A Pc`.
    pub fn perm_c(&self) -> &[usize] {
        &self.perm_c
    }

    /// SciPy's `SuperLU.perm_r`: row `i` of `A` is row `perm_r[i]` of
    /// `Pr A Pc`.
    pub fn perm_r(&self) -> &[usize] {
        &self.perm_r
    }

    /// Solve `A x = b` (`zgstrs`, no transpose).
    ///
    /// # Errors
    /// [`PetirError::LengthMismatch`] if `b` is the wrong length.
    pub fn solve(&self, b: &[Complex64]) -> Result<Vec<Complex64>> {
        let n = self.n;
        if b.len() != n {
            return Err(PetirError::LengthMismatch {
                expected: n,
                found: b.len(),
            });
        }
        let mut x = vec![ZERO; n];
        for (k, &v) in b.iter().enumerate() {
            put(&mut x, g(&self.perm_r, k)?, v)?;
        }
        let nsupers = self.xsup.len() - 1;
        // L y = Pr b.
        for s in 0..nsupers {
            let fsupc = g(&self.xsup, s)?;
            let nsupc = g(&self.xsup, s + 1)? - fsupc;
            let istart = g(&self.xlsub, fsupc)?;
            let nsupr = g(&self.xlsub, fsupc + 1)? - istart;
            let luptr = g(&self.xlusup, fsupc)?;
            let nrow = nsupr - nsupc;
            let top = x.get_mut(fsupc..fsupc + nsupc).ok_or(PetirError::Invalid)?;
            trsv_unit_lower(&self.lusup, luptr, nsupr, top)?;
            let mut work = vec![ZERO; nrow];
            if nsupc == 1 {
                // The one-column case subtracts directly.
                let xj = g(&x, fsupc)?;
                for i in 0..nrow {
                    let irow = g(&self.perm_r, g(&self.lsub, istart + nsupc + i)?)?;
                    sub_mul(&mut x, irow, xj, g(&self.lusup, luptr + nsupc + i)?)?;
                }
            } else {
                for j in 0..nsupc {
                    let xj = g(&x, fsupc + j)?;
                    for (i, w) in work.iter_mut().enumerate() {
                        *w = add(*w, xj.mul(g(&self.lusup, luptr + nsupc + i + j * nsupr)?));
                    }
                }
                for (i, &w) in work.iter().enumerate() {
                    let irow = g(&self.perm_r, g(&self.lsub, istart + nsupc + i)?)?;
                    let v = g(&x, irow)?.sub(w);
                    put(&mut x, irow, v)?;
                }
            }
        }
        // U x = y.
        for s in (0..nsupers).rev() {
            let fsupc = g(&self.xsup, s)?;
            let nsupc = g(&self.xsup, s + 1)? - fsupc;
            let nsupr = g(&self.xlsub, fsupc + 1)? - g(&self.xlsub, fsupc)?;
            let luptr = g(&self.xlusup, fsupc)?;
            for j in (0..nsupc).rev() {
                let v = g(&x, fsupc + j)?;
                if nsupc > 1 && v.re == 0.0 && v.im == 0.0 {
                    continue;
                }
                let xj = z_div(v, g(&self.lusup, luptr + j + j * nsupr)?);
                put(&mut x, fsupc + j, xj)?;
                for i in 0..j {
                    sub_mul(
                        &mut x,
                        fsupc + i,
                        xj,
                        g(&self.lusup, luptr + i + j * nsupr)?,
                    )?;
                }
            }
            for j in fsupc..fsupc + nsupc {
                let xj = g(&x, j)?;
                for i in g(&self.xusub, j)?..g(&self.xusub, j + 1)? {
                    sub_mul(&mut x, g(&self.usub, i)?, xj, g(&self.ucol, i)?)?;
                }
            }
        }
        let mut out = vec![ZERO; n];
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = g(&x, g(&self.perm_c, k)?)?;
        }
        Ok(out)
    }
}
