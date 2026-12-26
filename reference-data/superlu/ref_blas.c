/* SPDX-License-Identifier: AGPL-3.0-only
 *
 * The four BLAS routines SciPy's SuperLU calls, in reference-BLAS (netlib)
 * order, to be LD_PRELOADed in front of SciPy's OpenBLAS, whose kernels
 * depend on the CPU. Only the cases zsnode_bmod, zcolumn_bmod, zpanel_bmod
 * and zgstrs use are implemented; anything else aborts.
 *
 *   gcc -O2 -ffp-contract=off -fPIC -shared ref_blas.c -o libref_blas.so
 */
#include <stdio.h>
#include <stdlib.h>

typedef struct { double r, i; } z;

static void need(int ok, const char *what) {
    if (!ok) { fprintf(stderr, "ref_blas: unsupported %s\n", what); abort(); }
}
static void sub_mul(z *y, z x, z a) {
    double re = x.r * a.r - x.i * a.i, im = x.i * a.r + x.r * a.i;
    y->r -= re; y->i -= im;
}
static z divide(z a, z b) { /* dcomplex.c z_div */
    z c; double ratio, den;
    double br = b.r < 0 ? -b.r : b.r, bi = b.i < 0 ? -b.i : b.i;
    if (br <= bi) {
        ratio = b.r / b.i; den = b.i * (1 + ratio * ratio);
        c.r = (a.r * ratio + a.i) / den; c.i = (a.i * ratio - a.r) / den;
    } else {
        ratio = b.i / b.r; den = b.r * (1 + ratio * ratio);
        c.r = (a.r + a.i * ratio) / den; c.i = (a.i - a.r * ratio) / den;
    }
    return c;
}
static void trsv(int upper, int unit, int n, const z *a, int lda, z *x) {
    if (!upper) {
        for (int j = 0; j < n; j++) {
            if (x[j].r == 0 && x[j].i == 0) continue;
            if (!unit) x[j] = divide(x[j], a[j + (size_t)j * lda]);
            for (int i = j + 1; i < n; i++) sub_mul(&x[i], x[j], a[i + (size_t)j * lda]);
        }
    } else {
        for (int j = n - 1; j >= 0; j--) {
            if (x[j].r == 0 && x[j].i == 0) continue;
            if (!unit) x[j] = divide(x[j], a[j + (size_t)j * lda]);
            for (int i = 0; i < j; i++) sub_mul(&x[i], x[j], a[i + (size_t)j * lda]);
        }
    }
}
/* y := alpha A x + beta y, for alpha = 1 or -1 and beta = 0 or 1. */
static void gemv(int m, int n, z alpha, const z *a, int lda, const z *x, z beta, z *y) {
    int sub = alpha.r == -1;
    need((alpha.r == 1 || sub) && alpha.i == 0 && (beta.r == 0 || beta.r == 1) && beta.i == 0,
         "alpha/beta");
    if (beta.r == 0) for (int i = 0; i < m; i++) { y[i].r = 0; y[i].i = 0; }
    for (int j = 0; j < n; j++) {
        for (int i = 0; i < m; i++) {
            z v = a[i + (size_t)j * lda];
            if (sub) sub_mul(&y[i], x[j], v);
            else {
                y[i].r += x[j].r * v.r - x[j].i * v.i;
                y[i].i += x[j].i * v.r + x[j].r * v.i;
            }
        }
    }
}

void scipy_ztrsv_(const char *uplo, const char *trans, const char *diag, const int *n,
                  const z *a, const int *lda, z *x, const int *incx) {
    need(*trans == 'N' && *incx == 1, "ztrsv");
    trsv(*uplo == 'U', *diag == 'U', *n, a, *lda, x);
}
void scipy_zgemv_(const char *trans, const int *m, const int *n, const z *alpha, const z *a,
                  const int *lda, const z *x, const int *incx, const z *beta, z *y,
                  const int *incy) {
    need(*trans == 'N' && *incx == 1 && *incy == 1, "zgemv");
    gemv(*m, *n, *alpha, a, *lda, x, *beta, y);
}
void scipy_ztrsm_(const char *side, const char *uplo, const char *trans, const char *diag,
                  const int *m, const int *n, const z *alpha, const z *a, const int *lda,
                  z *b, const int *ldb) {
    need(*side == 'L' && *trans == 'N' && alpha->r == 1 && alpha->i == 0, "ztrsm");
    for (int j = 0; j < *n; j++)
        trsv(*uplo == 'U', *diag == 'U', *m, a, *lda, b + (size_t)j * *ldb);
}
void scipy_zgemm_(const char *transa, const char *transb, const int *m, const int *n,
                  const int *k, const z *alpha, const z *a, const int *lda, const z *b,
                  const int *ldb, const z *beta, z *c, const int *ldc) {
    need(*transa == 'N' && *transb == 'N', "zgemm");
    for (int j = 0; j < *n; j++)
        gemv(*m, *k, *alpha, a, *lda, b + (size_t)j * *ldb, *beta, c + (size_t)j * *ldc);
}
