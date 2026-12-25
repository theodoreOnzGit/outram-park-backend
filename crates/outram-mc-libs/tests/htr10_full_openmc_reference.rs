// SPDX-License-Identifier: AGPL-3.0-only

//! **OpenMC's recorded `k` on the full HTR-10 model at N = 9 to 20, and
//! OutramMC's records against it** (gh:#2231, gh:#2201).
//!
//! **Methodology.** `model.xml` is written from `nee_soon`'s
//! `assemble_explicit_triso` by `htr10_openmc_xml_export` and run, one file for
//! both codes, in OpenMC 0.16.0 (`617d35a`) with PETIR answering its maths
//! calls and in OutramMC (`examples/seker_bed_xml_keff.rs`): 10 000 particles,
//! 5 inactive and 135 active generations, seed 1, one thread. Pass: every
//! `source`, `k`, `fission`, `next` and `gen` line (bit patterns and bank
//! hashes; seconds dropped) is identical, and the last generation holds the
//! pinned combined `k`. Records and method:
//! `verification_and_validation/seker_bed_openmc/`.
//!
//! **Results** (2026-12-25): all 560 lines identical at each of the 12 heights;
//! the values in [`OPENMC_K`].
//!
//! **Re-pinned 2026-12-25.** The earlier values (0.88133 at N = 9 to 1.15771
//! at N = 20) came from a `model.xml` that wrote the control-rod and
//! absorber-ball slots as `~(a | b c)`, which OpenMC misreads, so it solved a
//! different geometry. With the exporter fixed the values move by -262 to
//! +178 pcm (chi-squared 17 on 12, taking 120 pcm as the sigma of a
//! difference between two different random walks).
//!
//! **What this checks:** the committed records. It does not run either code.

#![cfg(feature = "std")]

/// `(N, combined k, its standard deviation)`, OpenMC with PETIR's maths.
const OPENMC_K: [(usize, f64, f64); 12] = [
    (9, 0.8810771600869796, 0.000932244510816099),
    (10, 0.9231516682081522, 0.0008968294984214376),
    (11, 0.9594433679173417, 0.0008467141495441294),
    (12, 0.9931779596808267, 0.0008526921943990413),
    (13, 1.023469514065585, 0.0008638473539252156),
    (14, 1.0490645233908318, 0.0008270194259744065),
    (15, 1.0704127579248297, 0.0008300681619091002),
    (16, 1.0909014617116854, 0.0009012775239980111),
    (17, 1.1099765162464112, 0.000965011426603734),
    (18, 1.127936848217875, 0.0008146892458658112),
    (19, 1.1427632021588563, 0.0008653543187275115),
    (20, 1.1566150463656286, 0.0008462857787323002),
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

/// The compared lines of a record: everything but the seconds.
fn compared(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let kind = l.split_whitespace().next()?;
            match kind {
                "source" | "k" | "fission" | "next" => Some(l.to_string()),
                "gen" => l.rsplit_once(' ').map(|(head, _)| head.to_string()),
                _ => None,
            }
        })
        .collect()
}

#[test]
fn the_outrammc_records_are_identical_to_openmc() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("verification_and_validation/seker_bed_openmc/records");
    let read = |layers: usize, name: &str| {
        let path = folder.join(format!("N{layers:02}/{name}.txt"));
        match std::fs::read_to_string(&path) {
            Ok(text) => compared(&text),
            Err(e) => panic!("the record is committed: {}: {e}", path.display()),
        }
    };
    for (layers, _, _) in OPENMC_K {
        let openmc = read(layers, "openmc_petir_shim");
        let port = read(layers, "outrammc");
        assert_eq!(openmc.len(), 560, "N = {layers}");
        assert_eq!(openmc, port, "N = {layers}");
    }
}
