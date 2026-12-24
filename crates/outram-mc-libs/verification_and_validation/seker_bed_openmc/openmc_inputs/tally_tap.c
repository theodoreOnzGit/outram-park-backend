/* SPDX-License-Identifier: AGPL-3.0-only
 *
 * OpenMC clears its global tallies after every inactive batch
 * (`finalize_batch`, src/simulation.cpp), so a generation's collision,
 * absorption and track-length sums are gone before the C API can be asked.
 * This preload wraps `openmc::accumulate_tallies` and keeps each batch's value
 * over the source weight, as that function is about to accumulate it. It
 * changes nothing of OpenMC's: the histories are those of a run without it.
 *
 *     cc -O2 -shared -fPIC tally_tap.c -o libtally_tap.so -ldl
 *
 * libopenmc.so must be loaded with RTLD_GLOBAL, so RTLD_NEXT finds it.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

/* Collision, absorption, track length (`GlobalTally` order) of the batch. */
double seker_tap_estimates[3];

void _ZN6openmc18accumulate_talliesEv(void)
{
    static void (*real)(void);
    static int (*global_tallies)(double **);
    static const double *total_weight;
    double *values;
    int row;

    if (!real) {
        *(void **)&real = dlsym(RTLD_NEXT, "_ZN6openmc18accumulate_talliesEv");
        *(void **)&global_tallies = dlsym(RTLD_NEXT, "openmc_global_tallies");
        total_weight = dlsym(RTLD_NEXT, "_ZN6openmc10simulation12total_weightE");
        if (!real || !global_tallies || !total_weight) {
            fprintf(stderr, "tally_tap: OpenMC's symbols were not found\n");
            abort();
        }
    }
    global_tallies(&values);
    /* Columns: value, sum, sum of squares. */
    for (row = 0; row < 3; ++row)
        seker_tap_estimates[row] = values[3 * row] / *total_weight;
    real();
}
