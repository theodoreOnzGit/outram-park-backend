// SPDX-License-Identifier: AGPL-3.0-only

//! **OpenMC's recorded `k` on the old export of the full HTR-10 model**
//! (gh:#2231).
//!
//! **Not a reference for the assembled model (2026-12-25).** The `model.xml`
//! these runs used wrote the control-rod and absorber-ball slots as
//! `~(a | b c)`, which OpenMC misreads, so it solved a different geometry. The
//! values stay pinned to their records until the runs are repeated with the
//! fixed exporter. OutramMC is compared with OpenMC on the full model by
//! `htr10_full_bed_openmc.rs`.
//!
//! **Methodology.** OpenMC 0.16.0 (`617d35a`) with PETIR answering its maths
//! calls, N = 9 to 20, 10 000 particles, 5 inactive and 135 active
//! generations, seed 1, one thread. Records and method:
//! `verification_and_validation/seker_bed_openmc/`.
//!
//! **Results** (2026-12-25): the values in [`OPENMC_K`].
//!
//! **What this checks:** the committed records hold 140 generations per height
//! and end on these values.

#![cfg(feature = "std")]

/// `(N, combined k, its standard deviation)`, OpenMC with PETIR's maths.
const OPENMC_K: [(usize, f64, f64); 12] = [
    (9, 0.8813347668641169, 0.0007783065302378965),
    (10, 0.9228493378753757, 0.0008034689408538056),
    (11, 0.9600054285140377, 0.000976450963522906),
    (12, 0.994052575565235, 0.0008752711550279122),
    (13, 1.0226037736034013, 0.0008458324166118639),
    (14, 1.047280976216404, 0.000857416718972325),
    (15, 1.0726153693722444, 0.000794467515726278),
    (16, 1.0926170472613408, 0.0008479753750001283),
    (17, 1.1118694247714611, 0.0008733282396862852),
    (18, 1.1283646025879184, 0.0009087421968490456),
    (19, 1.1453855035342337, 0.0008583693094875999),
    (20, 1.1577070741178668, 0.0008297853485977798),
];

#[test]
fn the_openmc_reference_records_hold_the_pinned_k() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/seker_bed_openmc/records");
    for (layers, k, std) in OPENMC_K {
        let path = folder.join(format!("N{layers:02}/openmc_petir_shim.txt"));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => panic!("the record is committed: {}: {e}", path.display()),
        };
        let generations: Vec<Vec<&str>> = text
            .lines()
            .filter(|l| l.starts_with("gen "))
            .map(|l| l.split_whitespace().collect())
            .collect();
        assert_eq!(generations.len(), 140, "N = {layers}");
        let last = &generations[139];
        for (column, pinned) in [(7, k), (8, std)] {
            let recorded = last.get(column).map(|v| v.parse::<f64>().map(f64::to_bits));
            assert_eq!(recorded, Some(Ok(pinned.to_bits())), "N = {layers}");
        }
    }
}
