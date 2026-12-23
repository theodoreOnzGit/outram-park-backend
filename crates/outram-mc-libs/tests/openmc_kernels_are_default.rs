//! **The OpenMC-faithful collision kernels are what transport runs**
//! (maintainer decision 2026-11-11, gh:#1386).
//!
//! Methodology: build O-16 (ENDF/B-VIII.0, 293.6 K) through the ordinary path and
//! drive the nuclide-level collision samplers transport calls
//! (`Nuclide::sample_elastic_collision`, `sample_level_inelastic_scatter`) on one
//! seed. Each must equal the OpenMC-faithful translation
//! (`elastic_scatter_openmc`, `level_inelastic_scatter_openmc`) bit for bit,
//! with the same number of draws. Pass: bitwise equality over 200 draws per
//! energy.
//!
//! Result: passes; skipped without the O-16 tape. ~~A legacy kernel set was
//! also checked~~ **CHANGED 2026-12-22 (gh:#2150):** the legacy kernels are
//! deleted, their replacement being bit-identical to OpenMC on the bank tests.

#![cfg(feature = "std")] // needs files, threads or reports (gh:#1605)

use njoy_outram_park_fork::reference_data::reference_endf;
use outram_mc_libs::geometry::position::Direction;
use outram_mc_libs::material::nuclide::{Inelastic, Nuclide};
use outram_mc_libs::physics::scatter::{
    elastic_scatter_openmc, level_inelastic_scatter_openmc, scatter_ladder_xi, uniform_pm1,
};
use outram_mc_libs::rng::lcg::prn;
use uom::si::f64::ThermodynamicTemperature;
use uom::si::thermodynamic_temperature::kelvin;

fn o16() -> Option<Nuclide> {
    let p = reference_endf("n-008_O_016-ENDF8.0.endf")?;
    Nuclide::from_endf_file(&p, "O16", ThermodynamicTemperature::new::<kelvin>(293.6), 1.0e-3).ok()
}

fn same(a: (f64, Direction), b: (f64, Direction)) -> bool {
    a.0.to_bits() == b.0.to_bits()
        && a.1.u.to_bits() == b.1.u.to_bits()
        && a.1.v.to_bits() == b.1.v.to_bits()
        && a.1.w.to_bits() == b.1.w.to_bits()
}

#[test]
fn openmc_kernels_are_what_transport_runs() {
    let Some(nuc) = o16() else {
        println!("SKIP: O-16 tape absent");
        return;
    };

    let u = Direction::new(0.36, 0.48, 0.8);
    let (mut n_elastic, mut n_level) = (0usize, 0usize);
    for &e in &[1.0e3_f64, 2.5e5, 3.0e6, 7.0e6] {
        for k in 0..200u64 {
            let s0 = 0x1234_5678_9abc_def1_u64.wrapping_add(k * 7919);
            // elastic, default vs the OpenMC translation
            let mut a = s0;
            let got = nuc.sample_elastic_collision(e, u, 293.6, &mut a);
            let mut b = s0;
            let kt = nuc.free_gas_kt(293.6);
            let use_ptable = nuc.needs_urr_draw(e);
            let (eo, uo, _) = elastic_scatter_openmc(
                e,
                u,
                nuc.awr,
                kt,
                nuc.dbrc_table(),
                use_ptable,
                |s| nuc.sample_elastic_mu_cm(e, s).unwrap_or_else(|| uniform_pm1(s)),
                &mut b,
            );
            assert!(same(got, (eo, uo)), "default elastic differs from elastic_scatter_openmc at {e} eV");
            assert_eq!(a, b, "same number of draws");
            n_elastic += 1;
            // level inelastic
            let mut f = s0;
            if let Inelastic::Level { q, mt } = nuc.sample_inelastic(e, &mut f) {
                let s1 = f;
                let got = nuc.sample_level_inelastic_scatter(mt, q, e, u, &mut f);
                let mut g = s1;
                let mu = nuc.sample_inelastic_mu_cm(mt, e, &mut g).unwrap_or_else(|| uniform_pm1(&mut g));
                let want = level_inelastic_scatter_openmc(e, u, nuc.awr, q, mu, &mut g);
                assert!(same(got, want), "default level inelastic differs from level_inelastic_scatter_openmc");
                n_level += 1;
            }
        }
    }
    println!("elastic: {n_elastic} draws; level inelastic: {n_level}; all equal to the OpenMC translations");
    assert!(n_elastic > 0);
}

/// The reaction ladder draws as OpenMC does: an absorption variate only when
/// the absorption cross section is above zero (`src/physics.cpp:146`,
/// gh:#2201), and a scattering variate only for a surviving collision.
#[test]
fn the_two_draw_reaction_ladder() {
    let (abs, tot) = (0.3_f64, 1.0_f64);
    let (mut ours, mut reference) = (99_u64, 99_u64);
    let (mut absorbed, mut scattered) = (0, 0);
    for _ in 0..200 {
        let xi = scatter_ladder_xi(abs, tot, &mut ours);
        let first = prn(&mut reference) * tot;
        let expected = if first < abs {
            absorbed += 1;
            first
        } else {
            scattered += 1;
            abs + prn(&mut reference) * (tot - abs)
        };
        assert_eq!(xi.to_bits(), expected.to_bits());
        assert_eq!(ours, reference);
    }
    assert!(absorbed > 0 && scattered > 0);
    // No absorption: one draw, the scattering one.
    let xi = scatter_ladder_xi(0.0, tot, &mut ours);
    assert_eq!(xi.to_bits(), (prn(&mut reference) * tot).to_bits());
    assert_eq!(ours, reference);
}
