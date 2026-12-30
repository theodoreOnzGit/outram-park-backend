// SPDX-License-Identifier: AGPL-3.0-only
//! # Whole LIGGGHTS decks, filling included, bit for bit (gh:#2240)
//!
//! `in.pebble_bed` (354 pebbles, D/d = 6, `fix insert/pack` then 400 000
//! steps) run **from an empty box in the port**, so the insertion, its random
//! streams, the settle and the contact shear history are all the port's own.
//!
//! ## Methodology
//!
//! `reference-data/liggghts/in.pebble_bed_bits` is `in.pebble_bed` with a
//! full-precision `dump` added, run on LIGGGHTS `3d5c00f2` built by
//! `build_liggghts_petir.sh` with PETIR's libm preloaded (the port uses
//! PETIR's). Frames every 40 000 steps are converted by `dump2long.sh`.
//! The port uses `with_liggghts_neighbor_order` on the deck's box and skin.
//! Every pebble's position, velocity and angular velocity is compared bit for
//! bit at every frame.
//!
//! **Prediction (written before the first run, 2026-12-30):** every value
//! bit-identical: the insertion and each contact term have passed bit for bit
//! on smaller decks.
//!
//! `in.repose_lift` (`in.repose_lift_bits`, frames every 100 000 steps) is run
//! the same way: fill a mesh cylinder for 400 000 steps, `unfix ins`, settle
//! 200 000, lift the cylinder for 800 000, rest 300 000.
//!
//! `in.htr10` (27 554 pebbles, D/d = 30, flat floor) is the same again: pour
//! for 60 000 steps, `unfix ins`, settle 50 000; its two dumps (positions and
//! velocities, `htr10_floor_bits.csv`) are compared.
//!
//! `in.htr10_conus` (the conus slump: the settled HTR-10 bed released into
//! the discharge cone) is not a filling deck: both codes start from
//! `htr10_settled.csv`, and `htr10_conus_slump_bits.csv` holds the shimmed
//! run's frames at steps 2 000, 6 000 and 20 000.
//!
//! The friction cells `mu10_mur00`, `mu10_mur10` and `mu40_mur00` are the same
//! slump with `mu` and `mu_r` changed (`in.htr10_conus_*_bits`), final state.
//!
//! ## Results (2026-12-30)
//!
//! All seven decks: every pebble bit-identical at every frame compared.
//! The repose deck first differed (651 of 656 pebbles by step 100 000): the
//! port did not force a neighbour rebuild on an insertion step that inserted
//! nothing, as upstream's `force_reneighbor` does. It diverged after step
//! 60 000 and is fixed in `GranularSystem`.

use outram_park_fork_liggghts::boundary::Boundary;
use outram_park_fork_liggghts::granular::{GranularContactModel, GranularMaterial, RollingModel};
use outram_park_fork_liggghts::compute::{ComputeType, ThreadCount};
use outram_park_fork_liggghts::granular_system::GranularSystem;
use outram_park_fork_liggghts::insert::{
    Axis, InsertFix, InsertMode, InsertRegion, PackTarget, ParticleDistributionDiscrete,
    ParticleTemplateSphere,
};
use outram_park_fork_liggghts::mesh_wall::{MeshWall, MovingBoundary, WallGeometry};
use outram_park_fork_liggghts::neighbor_list::LiggghtsNeighbor;
use outram_park_fork_liggghts::particle::{Particle, Vec3};
use petir::mathf::RealMath;
use uom::si::f64::{Length, Mass, MassDensity, ThermodynamicTemperature, Velocity};
use uom::si::{
    length::meter, mass::kilogram, mass_density::kilogram_per_cubic_meter,
    thermodynamic_temperature::kelvin, velocity::meter_per_second,
};

fn m(v: f64) -> Length {
    Length::new::<meter>(v)
}

fn mps(v: f64) -> Velocity {
    Velocity::new::<meter_per_second>(v)
}

/// The rows of a `dump2long.sh` CSV: `(step, id, [x, v, omega])`, the last
/// three absent where the deck does not dump them.
fn frames(name: &str) -> Vec<(u64, usize, Vec<f64>)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference-data/liggghts")
        .join(name);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => panic!(
            "{} is committed with this crate's references: {e}",
            path.display()
        ),
    };
    text.lines()
        .skip(1)
        .map(|l| {
            let f: Vec<f64> = l
                .split(',')
                .map(|v| match v.parse() {
                    Ok(x) => x,
                    Err(e) => panic!("non-numeric field {v:?} in {name}: {e}"),
                })
                .collect();
            (f[0] as u64, f[1] as usize, f[2..].to_vec())
        })
        .collect()
}

/// The deck's later `run` commands, applied when `sys` reaches `step`.
type Boundaries<'a> = &'a [(u64, fn(&mut GranularSystem))];

/// Step `sys` to `target`, running each pending deck boundary on the way.
fn advance(sys: &mut GranularSystem, done: &mut u64, target: u64, pending: &mut Boundaries) {
    while let Some(&(at, apply)) = pending.first() {
        if at >= target {
            break;
        }
        sys.run((at - *done) as usize);
        *done = at;
        apply(sys);
        if let Err(e) = sys.begin_run() {
            panic!("run set-up at step {at}: {e}");
        }
        *pending = &pending[1..];
    }
    sys.run((target - *done) as usize);
    *done = target;
}

/// Step `sys` to each frame of `rows` and count particles whose nine values
/// are not bit-identical: `(step, particles, differing)`.
fn compare(
    sys: &mut GranularSystem,
    rows: &[(u64, usize, Vec<f64>)],
    mut pending: Boundaries,
) -> Vec<(u64, usize, usize)> {
    let mut out: Vec<(u64, usize, usize)> = Vec::new();
    let mut done = 0u64;
    let mut i = 0;
    while i < rows.len() {
        let step = rows[i].0;
        advance(sys, &mut done, step, &mut pending);
        let (mut count, mut differ) = (0, 0);
        while i < rows.len() && rows[i].0 == step {
            let (_, id, want) = &rows[i];
            let q = sys.particles()[*id - 1];
            let got = [
                q.position.x,
                q.position.y,
                q.position.z,
                q.velocity.x,
                q.velocity.y,
                q.velocity.z,
                q.angular_velocity.x,
                q.angular_velocity.y,
                q.angular_velocity.z,
            ];
            if got
                .iter()
                .zip(want)
                .any(|(a, b)| a.to_bits() != b.to_bits())
            {
                differ += 1;
            }
            count += 1;
            i += 1;
        }
        assert_eq!(
            sys.particles().len(),
            count,
            "particle count at step {step}"
        );
        println!("step {step}: {differ}/{count} pebbles differ");
        out.push((step, count, differ));
    }
    out
}

/// `in.pebble_bed`, filling included: 354 pebbles, 400 000 steps.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (354 pebbles through 400 000 steps); runs by default"
)]
fn pebble_bed_deck_with_filling_matches_liggghts() {
    let rows = frames("pebble_bed_bits.csv");
    let lo = Vec3::new(-0.035, -0.035, -0.005);
    let hi = Vec3::new(0.035, 0.035, 0.35);
    let material = GranularMaterial::new(5.0e6, 0.3, 0.5, 0.3).expect("valid material");
    let boundaries = vec![
        Boundary::cylinder(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0), 0.030).expect("cylinder"),
        Boundary::wall(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0)).expect("floor"),
    ];
    let mut sys = GranularSystem::new(
        Vec::new(),
        boundaries,
        GranularContactModel::hertz_history(material),
        Vec3::new(0.0, 0.0, -9.81),
        5.0e-6,
    )
    .expect("valid system");
    let template = ParticleTemplateSphere::new(
        15485863,
        1,
        m(0.005),
        MassDensity::new::<kilogram_per_cubic_meter>(2500.0),
    )
    .expect("valid template");
    let distribution = ParticleDistributionDiscrete::new(15485867, true, vec![(template, 1.0)])
        .expect("valid distribution");
    let region = InsertRegion::cylinder(Axis::Z, m(0.0), m(0.0), m(0.028), m(0.05), m(0.32))
        .expect("valid region");
    // insert_every 0 is the deck's `once`
    let fix = InsertFix::new(
        InsertMode::Pack(PackTarget::Particles(900)),
        32452843,
        distribution,
        region,
        0,
        lo,
        hi,
    )
    .expect("valid fix")
    .with_all_in(true)
    .with_constant_velocity(mps(0.0), mps(0.0), mps(-0.1));
    match sys.add_insertion(fix) {
        Ok(_) => {}
        Err(e) => panic!("the deck's insertion is valid: {e}"),
    }
    let mut sys = sys.with_liggghts_neighbor_order(
        LiggghtsNeighbor::new(lo, hi, 0.003).expect("valid neighbour order"),
    );
    let result = compare(&mut sys, &rows, &[]);
    assert_eq!(result.len(), 10, "ten frames");
    assert!(result.iter().all(|r| r.1 == 354 && r.2 == 0), "{result:?}");
}

/// `in.repose_lift`, filling included: 656 pebbles, 1 700 000 steps.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (656 pebbles through 1 700 000 steps); runs by default"
)]
fn repose_lift_deck_with_filling_matches_liggghts() {
    let rows = frames("repose_lift_bits.csv");
    let lo = Vec3::new(-0.30, -0.30, -0.010);
    let hi = Vec3::new(0.30, 0.30, 0.60);
    let material = GranularMaterial::new(5.0e6, 0.3, 0.5, 0.5).expect("valid material");
    let model = GranularContactModel::hertz_history(material)
        .with_rolling(RollingModel::cdt(0.1).expect("valid mu_r"));
    let stl_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference-data/liggghts/lift_cylinder.stl");
    let stl = match std::fs::read_to_string(&stl_path) {
        Ok(t) => t,
        Err(e) => panic!("{} is committed: {e}", stl_path.display()),
    };
    let cylinder = MovingBoundary::new(
        WallGeometry::Mesh(MeshWall::from_ascii_stl(&stl).expect("valid cylinder stl")),
        Vec3::zero(),
        Vec3::zero(),
        Vec3::zero(),
    );
    let floor = Boundary::wall(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0)).expect("floor");
    let mut sys = GranularSystem::new(
        Vec::new(),
        vec![floor],
        model,
        Vec3::new(0.0, 0.0, -9.81),
        5.0e-6,
    )
    .expect("valid system")
    .with_moving_walls(vec![cylinder]);
    let template = ParticleTemplateSphere::new(
        15485863,
        1,
        m(0.005),
        MassDensity::new::<kilogram_per_cubic_meter>(2500.0),
    )
    .expect("valid template");
    let distribution = ParticleDistributionDiscrete::new(15485867, true, vec![(template, 1.0)])
        .expect("valid distribution");
    let region = InsertRegion::cylinder(Axis::Z, m(0.0), m(0.0), m(0.049), m(0.006), m(0.135))
        .expect("valid region");
    let fix = InsertFix::new(
        InsertMode::Pack(PackTarget::Particles(600)),
        32452843,
        distribution,
        region,
        20_000,
        lo,
        hi,
    )
    .expect("valid fix")
    .with_all_in(true)
    .with_constant_velocity(mps(0.0), mps(0.0), mps(0.0));
    match sys.add_insertion(fix) {
        Ok(_) => {}
        Err(e) => panic!("the deck's insertion is valid: {e}"),
    }
    let mut sys = sys.with_liggghts_neighbor_order(
        LiggghtsNeighbor::new(lo, hi, 0.003).expect("valid neighbour order"),
    );
    let deck: Boundaries = &[
        (400_000, |s| s.remove_insertions()),
        (600_000, |s| {
            s.moving_walls_mut()[0].velocity = Vec3::new(0.0, 0.0, 0.02)
        }),
        (1_400_000, |s| {
            s.moving_walls_mut()[0].velocity = Vec3::zero()
        }),
    ];
    let result = compare(&mut sys, &rows, deck);
    assert_eq!(result.len(), 17, "seventeen frames");
    assert!(result.iter().all(|r| r.2 == 0), "{result:?}");
}

/// `in.htr10`, filling included: 27 554 pebbles, 110 000 steps.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (27 554 pebbles through 110 000 steps); runs by default"
)]
fn htr10_flat_floor_deck_with_filling_matches_liggghts() {
    let rows = frames("htr10_floor_bits.csv");
    let lo = Vec3::new(-1.0, -1.0, -0.05);
    let hi = Vec3::new(1.0, 1.0, 6.00);
    let material = GranularMaterial::new(5.0e8, 0.2, 0.5, 0.4).expect("valid material");
    let model = GranularContactModel::hertz_history(material)
        .with_rolling(RollingModel::cdt(0.1).expect("valid mu_r"));
    let boundaries = vec![
        Boundary::cylinder(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0), 0.90).expect("cylinder"),
        Boundary::wall(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0)).expect("floor"),
    ];
    let mut sys = GranularSystem::new(
        Vec::new(),
        boundaries,
        model,
        Vec3::new(0.0, 0.0, -9.81),
        3.5e-5,
    )
    .expect("valid system");
    let template = ParticleTemplateSphere::new(
        15485863,
        1,
        m(0.03),
        MassDensity::new::<kilogram_per_cubic_meter>(1730.0),
    )
    .expect("valid template");
    let distribution = ParticleDistributionDiscrete::new(15485867, true, vec![(template, 1.0)])
        .expect("valid distribution");
    let region = InsertRegion::cylinder(Axis::Z, m(0.0), m(0.0), m(0.90), m(0.03), m(5.60))
        .expect("valid region");
    let fix = InsertFix::new(
        InsertMode::Pack(PackTarget::Particles(27_000)),
        32452843,
        distribution,
        region,
        2_000,
        lo,
        hi,
    )
    .expect("valid fix")
    .with_all_in(true)
    .with_constant_velocity(mps(0.0), mps(0.0), mps(-0.5));
    match sys.add_insertion(fix) {
        Ok(_) => {}
        Err(e) => panic!("the deck's insertion is valid: {e}"),
    }
    let mut sys = sys.with_liggghts_neighbor_order(
        LiggghtsNeighbor::new(lo, hi, 0.018).expect("valid neighbour order"),
    );
    let deck: Boundaries = &[(60_000, |s| s.remove_insertions())];
    let result = compare(&mut sys, &rows, deck);
    assert_eq!(result.len(), 2, "the deck's two dumps");
    assert!(
        result.iter().all(|r| r.1 == 27_554 && r.2 == 0),
        "{result:?}"
    );
}

/// The conus slump of `in.htr10_conus` at friction `mu` and rolling friction
/// `mu_r`: every pebble of every frame in `csv` against the port.
fn conus_slump(mu: f64, mu_r: f64, csv: &str, frame_count: usize) {
    let rows = frames(csv);
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference-data/liggghts");
    let read = |name: &str| match std::fs::read_to_string(dir.join(name)) {
        Ok(t) => t,
        Err(e) => panic!("{name} is committed with this crate's references: {e}"),
    };
    let mass = 1730.0 * 4.0 / 3.0 * std::f64::consts::PI * 0.03_f64.r_powi(3);
    let mut start: Vec<(usize, Particle)> = read("htr10_settled.csv")
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<f64> = l
                .split(',')
                .map(|v| match v.parse() {
                    Ok(x) => x,
                    Err(e) => panic!("non-numeric field {v:?} in htr10_settled.csv: {e}"),
                })
                .collect();
            let p = Particle::new(
                Vec3::new(f[1], f[2], f[3]),
                Vec3::new(f[4], f[5], f[6]),
                Vec3::zero(),
                Mass::new::<kilogram>(mass),
                m(0.03),
                ThermodynamicTemperature::new::<kelvin>(300.0),
            )
            .expect("valid pebble");
            (f[0] as usize, p)
        })
        .collect();
    start.sort_by_key(|r| r.0);
    let material = GranularMaterial::new(5.0e8, 0.2, 0.5, mu).expect("valid material");
    let mut model = GranularContactModel::hertz_history(material);
    // the `mu_r = 0` decks carry no rolling model at all
    if mu_r > 0.0 {
        model = model.with_rolling(RollingModel::cdt(mu_r).expect("valid mu_r"));
    }
    let boundaries = vec![
        Boundary::cylinder(Vec3::zero(), Vec3::new(0.0, 0.0, 1.0), 0.90).expect("cylinder"),
        Boundary::wall(Vec3::new(0.0, 0.0, -0.61946), Vec3::new(0.0, 0.0, 1.0)).expect("valve"),
    ];
    let conus = MovingBoundary::new(
        WallGeometry::Mesh(
            MeshWall::from_ascii_stl(&read("htr10_discharge.stl")).expect("valid discharge mesh"),
        ),
        Vec3::zero(),
        Vec3::zero(),
        Vec3::zero(),
    );
    let mut sys = GranularSystem::new(
        start.into_iter().map(|r| r.1).collect(),
        boundaries,
        model,
        Vec3::new(0.0, 0.0, -9.81),
        3.5e-5,
    )
    .expect("valid system")
    .with_compute(ComputeType::CpuMultiThread(ThreadCount::Auto))
    .with_moving_walls(vec![conus])
    .with_liggghts_neighbor_order(
        LiggghtsNeighbor::new(
            Vec3::new(-1.0, -1.0, -0.70),
            Vec3::new(1.0, 1.0, 6.00),
            0.018,
        )
        .expect("valid neighbour order"),
    );
    let result = compare(&mut sys, &rows, &[]);
    assert_eq!(result.len(), frame_count, "frames in {csv}");
    assert!(
        result.iter().all(|r| r.1 == 27_554 && r.2 == 0),
        "{result:?}"
    );
}

/// `in.htr10_conus`: 27 554 pebbles slump into the discharge cone, 20 000 steps.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (27 554 pebbles through 20 000 steps); runs by default"
)]
fn htr10_conus_slump_deck_matches_liggghts() {
    conus_slump(0.4, 0.1, "htr10_conus_slump_bits.csv", 3);
}

/// Friction cell `mu10_mur00`, the slumped bed at step 20 000.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (27 554 pebbles through 20 000 steps); runs by default"
)]
fn htr10_conus_mu10_mur00_matches_liggghts() {
    conus_slump(0.1, 0.0, "htr10_conus_mu10_mur00_bits.csv", 1);
}

/// Friction cell `mu10_mur10`, the slumped bed at step 20 000.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (27 554 pebbles through 20 000 steps); runs by default"
)]
fn htr10_conus_mu10_mur10_matches_liggghts() {
    conus_slump(0.1, 0.1, "htr10_conus_mu10_mur10_bits.csv", 1);
}

/// Friction cell `mu40_mur00`, the slumped bed at step 20 000.
#[test]
#[cfg_attr(
    not(feature = "long-tests"),
    ignore = "long test (27 554 pebbles through 20 000 steps); runs by default"
)]
fn htr10_conus_mu40_mur00_matches_liggghts() {
    conus_slump(0.4, 0.0, "htr10_conus_mu40_mur00_bits.csv", 1);
}
