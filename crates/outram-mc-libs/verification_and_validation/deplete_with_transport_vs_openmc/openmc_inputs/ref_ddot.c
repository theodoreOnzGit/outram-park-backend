/* SPDX-License-Identifier: AGPL-3.0-only
 *
 * In-order `ddot` for recording OpenMC's depletion reference (gh:#2234).
 *
 * `ChainFissionHelper.update` sums the fission energy with `numpy.dot`.
 * NumPy's OpenBLAS picks a `ddot` kernel by CPU, and each adds the terms in
 * its own order, so the last bits of OpenMC's reaction rates depend on the
 * machine. Preloading this gives the reference-BLAS order, which
 * `dump_reference.py` needs for a reproducible record.
 *
 * Build: gcc -O2 -ffp-contract=off -fPIC -shared ref_ddot.c -o libref_ddot.so
 */
#include <stdint.h>

double scipy_cblas_ddot64_(int64_t n, const double *x, int64_t incx,
                           const double *y, int64_t incy) {
    double sum = 0.0;
    const double *px = incx < 0 ? x + (1 - n) * incx : x;
    const double *py = incy < 0 ? y + (1 - n) * incy : y;
    for (int64_t i = 0; i < n; i++)
        sum += px[i * incx] * py[i * incy];
    return sum;
}
