// SPDX-License-Identifier: AGPL-3.0-only

//! GitHub #205: the CLS / SCLS point-query state moved out of a global
//! `Mutex` into per-run state the driver owns. On the single-thread backend
//! the query order is unchanged, so every generation's `k` must be
//! **bit-identical** to what the Mutex version produced.
//!
//! Methodology: the FHR reference pebble on LOW embedded data (the model of
//! `dh_universe::tests::power_iteration_steps_keff_bit_for_bit`), 150
//! histories x [2 inactive + 3 active], default seed, one fresh universe per
//! run, treatments CLS and SCLS. `PINNED` holds the per-generation `k` bits
//! printed by the commit BEFORE the change (`5fdb7fd3b`), on the host that
//! printed them (x86-64 Linux, release).
//!
//! Second part: the multi-threaded backend, where the old lock consumed the
//! sampler stream in thread-arrival order (non-reproducible CLS, the live
//! defect of #205). Two runs on different thread counts must now agree bit
//! for bit.

#[path = "common/named_material.rs"]
mod named_material;
use named_material::named_material_in;

use outram_mc_libs::dh_universe::{DhTreatment, DhUniverse, PebbleParams};
use outram_mc_libs::material::material::Material;
use outram_mc_libs::material::nuclide::Nuclide;
use outram_mc_libs::physics::compute::{ComputeType, ThreadCount};
use outram_mc_libs::physics::keff::KeffSettings;

fn setup() -> (Vec<Nuclide>, Vec<Material>) {
    let nuclides: Vec<Nuclide> = ["U235", "U238", "O16", "C0", "Si28"]
        .iter()
        .map(|n| Nuclide::from_core(n).unwrap())
        .collect();
    let mat = |id: i32, composition: &[(&str, f64)]| named_material_in(&["U235", "U238", "O16", "C0", "Si28"], id, &format!("m{id}"), composition, 293.6);
    let materials = vec![
        mat(0, &[("U235", 4.40e-3), ("U238", 1.77e-2), ("O16", 2.27e-2), ("C0", 9.10e-3)]),
        mat(1, &[("C0", 5.02e-2)]),
        mat(2, &[("C0", 9.53e-2)]),
        mat(3, &[("Si28", 4.79e-2), ("C0", 4.79e-2)]),
        mat(4, &[("C0", 9.53e-2)]),
        mat(5, &[("C0", 8.53e-2)]),
        mat(6, &[("C0", 8.78e-2)]),
    ];
    (nuclides, materials)
}

fn settings(compute: ComputeType) -> KeffSettings {
    KeffSettings { compute, ..KeffSettings::new(150, 2, 3) }
}

fn k_bits(t: DhTreatment, compute: ComputeType) -> Vec<u64> {
    let (nuclides, materials) = setup();
    let u = DhUniverse::pebble(PebbleParams::fhr_reference().with_materials(materials), t).unwrap();
    u.keff(&nuclides, &settings(compute)).k_by_generation.iter().map(|k| k.to_bits()).collect()
}

// Re-pinned 2026-12-29 (gh:#2234): windowed multipole follows OpenMC's
// arithmetic (`ea5398b11`, `6b09ba91d`, gh:#2201), found by bisect.
// Old PINNED_CLS: 4608343234853175817, 4608422333614959371, 4608263688268649370,
// 4608263856989775070, 4608389308546732867. Old PINNED_SCLS: 4607674601192568086,
// 4609189727660862533, 4608458281747270351, 4608257012171371898, 4607797631697311149.
/// ~~Printed by commit `5fdb7fd3b` (the Mutex version)~~; see the module doc.
///
/// **RE-PINNED 2026-12-24 (gh:#2201):** no absorption variate is drawn when the
/// absorption cross section is zero, as OpenMC does (`0b457a2b9`). Cause shown
/// by putting the old draw back: the old values return. These are no longer the
/// Mutex version's bits; they pin today's stream.
/// Old `PINNED_CLS`: `4608484763905907234, 4608224209937744055, 4608091186029888642, 4607319171005153610, 4607742448590865707`.
/// Old `PINNED_SCLS`: `4607954734115426933, 4607990919318881655, 4608201754557579738, 4608141470626228026, 4607883598742223999`.
const PINNED_CLS: &[u64] = &[
    4607871261575088706,
    4608385294760294430,
    4608138266356421168,
    4608116324075977072,
    4608661239817928750,
];
const PINNED_SCLS: &[u64] = &[
    4607917082453828635,
    4608092333415610748,
    4607980741198391695,
    4608149013626426952,
    4607669680844841289,
];

#[test]
fn single_thread_cls_and_scls_are_bit_identical_to_the_mutex_version() {
    let cls = k_bits(DhTreatment::ChordLength, ComputeType::CpuSingleThread);
    let scls = k_bits(DhTreatment::Scls, ComputeType::CpuSingleThread);
    assert_eq!(cls, PINNED_CLS, "CLS k moved");
    assert_eq!(scls, PINNED_SCLS, "SCLS k moved");
}

/// The live defect of #205: multi-threaded CLS consumed one sampler stream in
/// lock-arrival order, so two runs differed (measured on 2026-09-14: +3028 pcm
/// between two identical runs). With per-history state seeded from
/// (generation, history) the thread count cannot matter.
#[test]
fn multi_thread_cls_is_reproducible_across_thread_counts() {
    let one = k_bits(DhTreatment::ChordLength, ComputeType::CpuMultiThread(ThreadCount::Fixed(1)));
    let three = k_bits(DhTreatment::ChordLength, ComputeType::CpuMultiThread(ThreadCount::Fixed(3)));
    let again = k_bits(DhTreatment::ChordLength, ComputeType::CpuMultiThread(ThreadCount::Fixed(3)));
    assert_eq!(one, three, "CLS k depends on the thread count");
    assert_eq!(three, again, "CLS k differs between identical runs");
}

/// Same for SCLS: its retained inclusions are per-history state in the
/// parallel drivers.
#[test]
fn multi_thread_scls_is_reproducible_across_thread_counts() {
    let one = k_bits(DhTreatment::Scls, ComputeType::CpuMultiThread(ThreadCount::Fixed(1)));
    let three = k_bits(DhTreatment::Scls, ComputeType::CpuMultiThread(ThreadCount::Fixed(3)));
    assert_eq!(one, three, "SCLS k depends on the thread count");
}
