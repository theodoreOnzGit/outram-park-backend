# SPDX-License-Identifier: AGPL-3.0-only
"""SciPy's spsolve / splu on small complex systems, recorded bit for bit.

Run with NumPy's SIMD off and reference-order BLAS preloaded:

    gcc -O2 -ffp-contract=off -fPIC -shared ref_blas.c -o /tmp/libref_blas.so
    NPY_DISABLE_CPU_FEATURES="X86_V3 X86_V4 AVX512_ICL AVX512_SPR" \
    LD_PRELOAD=/tmp/libref_blas.so python make_reference.py > spsolve_reference.txt

Recorded with SciPy 1.18.1, NumPy 2.5.5, Python 3.13.
Each case: `case n nnz`, col_ptr, row_idx, values, rhs, perm_c, perm_r, x
(spsolve), with doubles as hexadecimal bit patterns.
"""
import numpy as np
from scipy.sparse import csc_array
from scipy.sparse.linalg import splu, spsolve

rng = np.random.default_rng(2234)


def hx(v):
    return " ".join(f"{x:016x}" for x in np.asarray(v, np.float64).view(np.uint64))


def burnup_like(n, per_col, dense_cols, arrows=0):
    """Decay-chain structure: a negative diagonal, a few feeds per column and
    some columns (fission yields) feeding many rows."""
    a = np.zeros((n, n), dtype=np.complex128)
    for j in range(n):
        k = int(rng.integers(0, per_col + 1))
        for i in rng.choice(n, size=min(k, n), replace=False):
            a[i, j] = 10.0 ** rng.uniform(-6, 1)
    for j in rng.choice(n, size=min(dense_cols, n), replace=False):
        for i in rng.choice(n, size=n // 3, replace=False):
            a[i, j] = 10.0 ** rng.uniform(-8, -2)
    for k in range(arrows):
        a[n - 1 - 2 * k, :] = 10.0 ** rng.uniform(-6, 0, n)
        a[:, 2 * k] = 10.0 ** rng.uniform(-6, 0, n)
    a[np.diag_indices(n)] = -(10.0 ** rng.uniform(-9, 2, n))
    theta = 3.509103608414918 + 8.436198985884374j
    a[np.diag_indices(n)] -= theta
    return a


cases = [(1, 0, 0), (2, 1, 0), (5, 2, 1), (12, 2, 1), (30, 2, 2), (30, 6, 3),
         (60, 2, 4), (60, 4, 6), (120, 3, 8), (120, 12, 0), (250, 3, 10), (250, 8, 30),
         # A wide supernode, and rows and columns past COLAMD's dense cut-off.
         (60, 60, 0), (200, 2, 3, 2)]
for case in cases:
    n = case[0]
    a = csc_array(burnup_like(*case))
    a.sum_duplicates()
    b = (rng.standard_normal(n) * 10.0 ** rng.uniform(-3, 3, n)).astype(np.complex128)
    b[rng.random(n) < 0.3] = 0.0
    x = np.atleast_1d(spsolve(a, b))
    lu = splu(a)
    assert np.array_equal(np.atleast_1d(lu.solve(b)).view(np.uint64), x.view(np.uint64))
    print("case", n, a.nnz)
    print(" ".join(map(str, a.indptr)))
    print(" ".join(map(str, a.indices)))
    print(hx(a.data.view(np.float64)))
    print(hx(b.view(np.float64)))
    print(" ".join(map(str, lu.perm_c)))
    print(" ".join(map(str, lu.perm_r)))
    print(hx(x.view(np.float64)))
