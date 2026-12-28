#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;
/// Material composition and macroscopic cross-section lookup.
///
/// C++ source: `src/material.cpp` (1603 LOC), `include/openmc/material.h`.
///
/// A `Material` is a mixture of nuclides at specified atom/weight densities.
/// During transport, the material provides:
///   - Macroscopic total cross section Σ_t (sum of nuclide contributions)
///   - Nuclide sampling (select which nuclide the neutron collides with)
///   - Temperature for Doppler-broadened cross-section lookup

/// A nuclide component within a material.
#[derive(Debug, Clone)]
pub struct NuclideComponent {
    /// Index into the global nuclide array.
    pub nuclide_idx: usize,
    /// Atom density in atoms/barn·cm.
    pub atom_density: f64,
}

use crate::geometry::position::Direction;
use alloc::sync::Arc;
use crate::material::composition::{DensityUnits, PercentType};
use crate::material::nuclide::Nuclide;

/// What a material was built from: nuclides by name, as `openmc.Material`
/// holds them. Empty for one made straight from list positions
/// ([`Material::from_components`]).
#[derive(Debug, Clone, Default)]
pub struct Composition {
    /// `(nuclide, percent)`.
    pub nuclides: Vec<(String, f64)>,
    /// `percent_type` of each entry of `nuclides`.
    pub percent_types: Vec<PercentType>,
    /// `nuclides` are final atom densities \[atoms/barn-cm\], given with
    /// `set_densities`: nothing normalises them.
    pub final_densities: bool,
    /// `set_density`; `None` is OpenMC's default, `'sum'`.
    pub density: Option<(DensityUnits, f64)>,
    /// The id given by the caller, if any.
    pub id: Option<i32>,
    /// `material.volume` \[cm^3\].
    pub volume_cm3: Option<f64>,
    /// `(table, fraction)` of each S(alpha, beta) table.
    pub s_alpha_beta: Vec<(String, f64)>,
    /// `(entry of `nuclides`, table)` for [`Material::add_nuclide_bound`]:
    /// a table that applies to that entry alone. OpenMC has no equivalent.
    pub bound: Vec<(usize, String)>,
    /// Nuclides scattering isotropically in the lab.
    pub isotropic: Vec<String>,
    /// Creation order.
    pub serial: usize,
    /// Whether the temperature was set.
    pub temperature_set: bool,
}

impl NuclideComponent {
    /// Nuclide `nuclide_idx` at `atom_density` atoms/barn·cm.
    #[must_use]
    pub fn new(nuclide_idx: usize, atom_density: f64) -> Self {
        NuclideComponent { nuclide_idx, atom_density }
    }
}
use crate::rng::lcg::prn;

/// Upper bound on tabulated precursor groups per [`MacroXs`]; OpenMC's
/// `MAX_DELAYED_GROUPS` (`include/openmc/constants.h`).
pub const MAX_DELAYED_GROUPS: usize = 8;

/// Macroscopic cross sections of a material at one energy \[cm⁻¹\].
///
/// Each channel is Σ_x(E) = Σ_i N_i · σ_x,i(E), with N_i the atom density
/// \[atoms/barn·cm\] and σ in barn, so the product is in cm⁻¹.
#[derive(Debug, Clone, Copy, Default)]
pub struct MacroXs {
    /// Total Σ_t \[cm⁻¹\] — governs the distance-to-collision sample.
    pub total: f64,
    /// Elastic scattering Σ_s \[cm⁻¹\].
    pub elastic: f64,
    /// Fission Σ_f \[cm⁻¹\].
    pub fission: f64,
    /// Fission production ν̄·Σ_f \[cm⁻¹\] — the k-eigenvalue source term.
    pub nu_fission: f64,
    /// Set only by [`Material::nuclide_macro_xs_urr`]: `(σ_t − σ_a) N` in
    /// upstream's order of operations (`tally_scoring.cpp:626`), which the
    /// difference of the two products above does not give to the last bit.
    pub nuclide_scatter: Option<f64>,
    /// (n,gamma) Σ \[cm⁻¹\], filled only for a tally that scores it
    /// ([`Material::n_gamma_macro_xs`]); zero otherwise.
    pub n_gamma: f64,
    /// **Delayed** fission production ν̄_d·Σ_f \[cm⁻¹\] (GitHub #262).
    ///
    /// Zero for a material whose nuclides carry no ENDF MF=1/455. That zero is
    /// a statement about the *data*, not a measurement of the delayed
    /// fraction: `Material::has_delayed_data` distinguishes the two, and a
    /// kinetics calculation that ignores the distinction would report
    /// β_eff = 0 for a system whose evaluations simply do not carry MT=455.
    pub nu_fission_delayed: f64,
    /// Precursor-decay-weighted delayed production `Σ_k λ_k ν̄_d,k Σ_f`
    /// \[cm⁻¹ s⁻¹\] — upstream's `SCORE_DECAY_RATE`
    /// (`src/tallies/tally_scoring.cpp:773`), summed over groups.
    pub decay_rate: f64,
    /// **Per precursor group** delayed production `ν̄_d,k·Σ_f` \[cm⁻¹\], with
    /// `ν̄_d,k = ν̄_d(E)·p_k(E)` — the quantity upstream's analytic
    /// `delayed-nu-fission` route deposits into each `DelayedGroupFilter` bin
    /// (`src/tallies/tally_scoring.cpp:705`, `nu(E, delayed, d)`).
    /// Indexed by the **0-based** group (upstream's `d` is 1-based). Groups at
    /// or beyond [`MAX_DELAYED_GROUPS`] are not tabulated here (upstream stops
    /// at the same constant, `include/openmc/constants.h`); the totals above
    /// still include them. GitHub #262.
    pub nu_fission_delayed_group: [f64; MAX_DELAYED_GROUPS],
    /// **Per precursor group** `λ_k·ν̄_d,k·Σ_f` \[cm⁻¹ s⁻¹\] — what upstream's
    /// `SCORE_DECAY_RATE` deposits into each delayed-group bin
    /// (`tally_scoring.cpp:773`, `yield * rate`). `Σ_k` of this equals
    /// [`Self::decay_rate`]. 0-based group index.
    pub decay_rate_group: [f64; MAX_DELAYED_GROUPS],
    /// Absorption Σ_a \[cm⁻¹\] — **radiative capture + fission** (i.e. every
    /// reaction with no neutron in the exit channel, plus fission), aggregated
    /// from each nuclide's [`crate::material::nuclide::MicroXS::absorption`].
    ///
    /// This is the real absorption, **not** `Σ_t − Σ_elastic` — it excludes
    /// inelastic scatter, (n,2n) and (n,3n), which keep or multiply the neutron.
    /// Mirrors OpenMC's `Nuclide::create_derived` (`src/nuclide.cpp:409-417`):
    /// the energy-dependent sum of the non-redundant *disappearance* reactions
    /// (MT 101–117, 600–849, …) and fission.
    pub absorption: f64,
}

#[derive(Debug, Clone)]
/// A material — mixture of nuclides.  Maps to `openmc::Material`.
pub struct Material {
    pub id: i32,
    pub name: String,
    pub components: Vec<NuclideComponent>,
    /// Temperature in Kelvin, passed to every cross-section lookup for this
    /// material. ~~**Only windowed-multipole (`Core`) nuclides use it**~~
    /// **Only windowed-multipole data use it** (corrected 2026-10-18, GitHub
    /// #948): the LOW (`Core`) tier, and a pointwise nuclide with WMP
    /// attached by `Nuclide::with_multipole` (inside its WMP range, and for
    /// its elastic kinematics at every energy). A pointwise nuclide without
    /// WMP (from ENDF reconstruction or an ACE table) is already broadened at
    /// its build temperature and ignores it. Verified 2026-09-27: set to 1200 K on ACE nuclides, `k` is
    /// bit-identical (`tests/temperature_precedence.rs`,
    /// `docs/temperatures.md`).
    pub temperature_kelvin: f64,
    /// Global indices of the nuclides whose scattering is isotropic in the
    /// laboratory frame (`Material.make_isotropic_in_lab`, `p0_`). Empty for
    /// the evaluation's angular laws. Applied by the surface-tracking CSG
    /// driver only.
    pub isotropic_in_lab: Vec<usize>,
    /// Nuclide names and the rest of what it was built from. Transport
    /// reads none of it.
    pub composition: Arc<Composition>,
}

impl Material {
    /// A material from its parts; `components` index the global nuclide array.
    #[must_use]
    pub fn from_components(
        id: i32,
        name: impl Into<String>,
        components: Vec<NuclideComponent>,
        temperature_kelvin: f64,
    ) -> Self {
        Material { id, name: name.into(), components, temperature_kelvin, isotropic_in_lab: Vec::new(), composition: Arc::default() }
    }

    /// The primary's direction after scattering off `nuclide`, resampled
    /// isotropically if the material says so (`scatter`, `physics.cpp`).
    #[must_use]
    pub fn lab_direction(&self, nuclide: usize, u: Direction, seed: &mut u64) -> Direction {
        if !self.isotropic_in_lab.contains(&nuclide) {
            return u;
        }
        let (x, y, z) = crate::rng::distributions::isotropic_direction_openmc(seed);
        Direction::new(x, y, z)
    }

    /// Macroscopic cross sections at energy `e` \[eV\], summed over all nuclides.
    ///
    /// `nuclides` is the global nuclide array; each component indexes into it.
    /// Uses the material temperature for Doppler-broadened lookups.
    pub fn macro_xs(&self, e: f64, nuclides: &[Nuclide]) -> MacroXs {
        self.macro_xs_with(e, nuclides, None, |nuc, _idx| nuc.xs_at_energy(e, self.temperature_kelvin))
    }

    fn macro_xs_with<F>(&self, e: f64, nuclides: &[Nuclide], only: Option<usize>, mut micro: F) -> MacroXs
    where
        F: FnMut(&Nuclide, usize) -> crate::material::nuclide::MicroXS,
    {
        let mut m = MacroXs::default();
        for c in self.components.iter().filter(|c| only.is_none_or(|i| i == c.nuclide_idx)) {
            let x = micro(&nuclides[c.nuclide_idx], c.nuclide_idx);
            m.total += c.atom_density * x.total;
            m.elastic += c.atom_density * x.elastic;
            m.fission += c.atom_density * x.fission;
            m.nu_fission += c.atom_density * x.nu_fission;
            m.absorption += c.atom_density * x.absorption;
            // Delayed split (GitHub #262). `x.fission` is the microscopic
            // fission cross section, so the delayed production is
            // `sigma_f * nu_d(E)` and the decay-rate score weights each
            // group's share by its own lambda.
            let nuc = &nuclides[c.nuclide_idx];
            if x.fission > 0.0 {
                if let Some(d) = nuc.delayed() {
                    let nu_d = d.nu_delayed_at(e);
                    m.nu_fission_delayed += c.atom_density * x.fission * nu_d;
                    for k in 0..d.n_groups() {
                        let nu_dk = nu_d * d.group_fraction(k, e);
                        m.decay_rate += c.atom_density * x.fission * nu_dk * d.lambda[k];
                        if k < MAX_DELAYED_GROUPS {
                            m.nu_fission_delayed_group[k] += c.atom_density * x.fission * nu_dk;
                            m.decay_rate_group[k] +=
                                c.atom_density * x.fission * nu_dk * d.lambda[k];
                        }
                    }
                }
            }
        }
        m
    }

    /// **Prompt** fission production ν̄_p·Σ_f \[cm⁻¹\] = `nu_fission −
    /// nu_fission_delayed`, floored at zero.
    ///
    /// See [`crate::material::nuclide::Nuclide::nu_prompt`] for why the floor
    /// is there and how large it has ever needed to be.
    pub fn nu_fission_prompt(xs: &MacroXs) -> f64 {
        (xs.nu_fission - xs.nu_fission_delayed).max(0.0)
    }

    /// Whether **every** fissionable nuclide in this material carries
    /// delayed-neutron data.
    ///
    /// A kinetics result from a material where this is `false` is missing part
    /// of its delayed production and the β it produces is a lower bound, not a
    /// measurement. Exposed so a caller can refuse rather than quietly report
    /// the smaller number.
    pub fn has_delayed_data(&self, nuclides: &[Nuclide]) -> bool {
        self.components.iter().all(|c| {
            let n = &nuclides[c.nuclide_idx];
            n.delayed().is_some() || !n.is_fissionable()
        })
    }

    /// Macroscopic total cross section Σ_t(E) \[cm⁻¹\] = Σ_i N_i·σ_t,i(E).
    pub fn macro_xs_total(&self, e: f64, nuclides: &[Nuclide]) -> f64 {
        self.components
            .iter()
            .map(|c| {
                // `total_at_energy`, not `xs_at_energy(..).total`: identical
                // value, but it skips ~45 grid evaluations per nuclide that
                // this sum discards. See `Nuclide::total_at_energy`.
                c.atom_density * nuclides[c.nuclide_idx].total_at_energy(e, self.temperature_kelvin)
            })
            .sum()
    }

    /// An upper bound on Σ_t(E) \[cm⁻¹\] over every URR band, for
    /// delta-tracking majorants (GitHub #407). Equal to
    /// [`Self::macro_xs_total`] outside the unresolved range.
    pub fn macro_xs_total_upper_bound(&self, e: f64, nuclides: &[Nuclide]) -> f64 {
        self.components
            .iter()
            .map(|c| c.atom_density * nuclides[c.nuclide_idx].total_upper_bound(e, self.temperature_kelvin))
            .sum()
    }

    /// Sample which nuclide the neutron collides with, weighted by each
    /// nuclide's contribution N_i·σ_t,i(E) to the macroscopic total.
    ///
    /// Returns the **component index** (into `self.components`). Assumes at least
    /// one component with positive total XS; the RNG draw is clamped to the last
    /// component to stay in bounds against floating-point round-off.
    pub fn sample_nuclide(&self, e: f64, seed: &mut u64, nuclides: &[Nuclide]) -> usize {
        // `selection_total` is `xs_at_energy(..).total` on SpeedTier::Standard
        // and the exactly-equal total-only path on the faster tiers, so the
        // nuclide chosen for a given random number is the same on every exact
        // tier.
        let sigma_t: f64 = self
            .components
            .iter()
            .map(|c| c.atom_density * nuclides[c.nuclide_idx].selection_total(e, self.temperature_kelvin))
            .sum();
        let xi = prn(seed) * sigma_t;
        let mut acc = 0.0;
        for (i, c) in self.components.iter().enumerate() {
            acc += c.atom_density * nuclides[c.nuclide_idx].selection_total(e, self.temperature_kelvin);
            // OpenMC's `prob >= cutoff` (`src/physics.cpp:545`).
            if acc >= xi {
                return i;
            }
        }
        self.components.len() - 1
    }
}

/// **Each nuclide's cross sections at the particle's current energy**
/// (gh:#2154), OpenMC's per-particle `NuclideMicroXS` cache
/// (`p.neutron_xs(i_nuclide)`, refreshed only when `E`, `sqrtkT` or the
/// S(a,b) state changed, `Particle::update_neutron_xs`, `src/particle.cpp`).
///
/// **The URR stream is not part of the key** (gh:#2197). A hit returns the
/// probability-table band drawn when the entry was made, even if the stream has
/// moved since. That happens to a particle revived from the secondary bank
/// (an (n,2n) daughter, a split) at an energy its parent already evaluated:
/// OpenMC reuses the parent's band, because it clears this cache only when a
/// new source history starts (`initialize_history`, `src/simulation.cpp`), so
/// make one cache per source history. ~~Keyed per nuclide on
/// `(E, T, urr_seed)`~~ until 2026-12-23, which drew a fresh band there.
#[derive(Debug, Clone, Default)]
pub struct NuclideXsCache {
    entries: Vec<Option<CacheEntry>>,
}

#[derive(Debug, Clone, Copy)]
struct CacheEntry {
    key: (u64, u64),
    /// The URR stream the entry was made with; later lazy fills use it too.
    urr_seed: u64,
    total: Option<f64>,
    micro: Option<crate::material::nuclide::MicroXS>,
}

impl NuclideXsCache {
    fn entry(&mut self, idx: usize, key: (u64, u64), urr_seed: u64) -> &mut CacheEntry {
        if self.entries.len() <= idx {
            self.entries.resize(idx + 1, None);
        }
        let slot = &mut self.entries[idx];
        match slot {
            Some(en) if en.key == key => {}
            _ => *slot = Some(CacheEntry { key, urr_seed, total: None, micro: None }),
        }
        match slot {
            Some(en) => en,
            None => unreachable!("slot was just filled"),
        }
    }

    /// The total \[b\] [`Material::macro_xs_total_urr`] and
    /// [`Material::sample_nuclide_urr`] read for nuclide `idx`.
    pub fn total(&mut self, nuc: &Nuclide, idx: usize, e: f64, temp_k: f64, urr_seed: u64) -> f64 {
        let en = self.entry(idx, (e.to_bits(), temp_k.to_bits()), urr_seed);
        if let Some(t) = en.total {
            return t;
        }
        let t = if nuc.needs_urr_draw(e) {
            nuc.band_total(e, temp_k, urr_xi(nuc.urr_index(idx), en.urr_seed))
        } else {
            nuc.selection_total(e, temp_k)
        };
        en.total = Some(t);
        t
    }

    /// The micro set [`Material::macro_xs_urr`] reads for nuclide `idx`.
    pub fn micro(&mut self, nuc: &Nuclide, idx: usize, e: f64, temp_k: f64, urr_seed: u64) -> crate::material::nuclide::MicroXS {
        let en = self.entry(idx, (e.to_bits(), temp_k.to_bits()), urr_seed);
        if let Some(m) = en.micro {
            return m;
        }
        let m = if nuc.needs_urr_draw(e) {
            nuc.xs_at_energy_urr(e, temp_k, urr_xi(nuc.urr_index(idx), en.urr_seed))
        } else {
            nuc.xs_at_energy(e, temp_k)
        };
        en.micro = Some(m);
        m
    }

    /// The sampled probability-table capture behind [`Self::micro`] for the
    /// same lookup, from the same band (gh:#2234). `None` outside the tables.
    pub(crate) fn urr_capture(&mut self, nuc: &Nuclide, idx: usize, e: f64, temp_k: f64, urr_seed: u64) -> Option<f64> {
        if !nuc.needs_urr_draw(e) {
            return None;
        }
        let seed = self.entry(idx, (e.to_bits(), temp_k.to_bits()), urr_seed).urr_seed;
        nuc.xs_and_capture_urr(e, temp_k, urr_xi(nuc.urr_index(idx), seed)).1
    }
}

impl Material {
    /// ~~The uncached `macro_xs_total_urr`~~ **REMOVED 2026-12-20** (maintainer: "delete the old uncached lookups"): the lookup through `cache`, OpenMC's per-particle micro cache (gh:#2154).
    pub fn macro_xs_total_urr(&self, e: f64, nuclides: &[Nuclide], urr_seed: u64, cache: &mut NuclideXsCache) -> f64 {
        let mut s = 0.0;
        for c in &self.components {
            s += c.atom_density * cache.total(&nuclides[c.nuclide_idx], c.nuclide_idx, e, self.temperature_kelvin, urr_seed);
        }
        s
    }

    /// ~~The uncached `macro_xs_urr`~~ **REMOVED 2026-12-20** (maintainer: "delete the old uncached lookups"): the lookup through `cache`, OpenMC's per-particle micro cache (gh:#2154).
    pub fn macro_xs_urr(&self, e: f64, nuclides: &[Nuclide], urr_seed: u64, cache: &mut NuclideXsCache) -> MacroXs {
        let t = self.temperature_kelvin;
        self.macro_xs_with(e, nuclides, None, |nuc, idx| cache.micro(nuc, idx, e, t, urr_seed))
    }

    /// The part of [`Self::macro_xs_urr`] carried by one nuclide: what a
    /// tally's nuclide bin scores (`score_tracklength_tally_general`,
    /// `tally_scoring.cpp:2430`). Zero where the material has none of it.
    pub fn nuclide_macro_xs_urr(&self, nuclide: usize, e: f64, nuclides: &[Nuclide], urr_seed: u64, cache: &mut NuclideXsCache) -> MacroXs {
        let t = self.temperature_kelvin;
        let mut difference = 0.0;
        let mut xs = self.macro_xs_with(e, nuclides, Some(nuclide), |nuc, idx| {
            let micro = cache.micro(nuc, idx, e, t, urr_seed);
            difference = micro.total - micro.absorption;
            micro
        });
        let density = self.components.iter().filter(|c| c.nuclide_idx == nuclide).map(|c| c.atom_density).sum::<f64>();
        xs.nuclide_scatter = Some(difference * density);
        xs
    }

    /// Σ of (n,gamma) over the material, or over one nuclide of it
    /// (`only`), at `e` \[eV\]: each nuclide's `get_nuclide_xs` value times
    /// its density (`src/tallies/tally_scoring.cpp:522-541`, gh:#2201).
    pub fn n_gamma_macro_xs(&self, only: Option<usize>, e: f64, nuclides: &[Nuclide], urr_seed: u64, cache: &mut NuclideXsCache) -> f64 {
        let mut sum = 0.0;
        for c in &self.components {
            if only.is_some_and(|i| i != c.nuclide_idx) {
                continue;
            }
            let nuclide = &nuclides[c.nuclide_idx];
            // Sampled tables or multipole data: absorption - fission.
            let sigma = if nuclide.needs_urr_draw(e) || nuclide.multipole_at(e).is_some() {
                let x = cache.micro(nuclide, c.nuclide_idx, e, self.temperature_kelvin, urr_seed);
                x.absorption - x.fission
            } else {
                nuclide.tabulated_xs(102, e)
            };
            sum += sigma * c.atom_density;
        }
        sum
    }

    /// ~~The uncached `macro_total_nu_fission_urr`~~ **REMOVED 2026-12-20** (maintainer: "delete the old uncached lookups"): the lookup through `cache`, OpenMC's per-particle micro cache (gh:#2154).
    pub fn macro_total_nu_fission_urr(
        &self,
        e: f64,
        nuclides: &[Nuclide],
        urr_seed: u64,
        cache: &mut NuclideXsCache,
    ) -> (f64, f64) {
        let mut total = 0.0;
        let mut nu_fission = 0.0;
        for c in &self.components {
            let x = cache.micro(&nuclides[c.nuclide_idx], c.nuclide_idx, e, self.temperature_kelvin, urr_seed);
            total += c.atom_density * x.total;
            nu_fission += c.atom_density * x.nu_fission;
        }
        (total, nu_fission)
    }

    /// OpenMC's `sample_nuclide` (`src/physics.cpp:528-552`) on the cached
    /// totals, with no allocation (gh:#2154): `cutoff = xi * sigma_t`, the
    /// first component with `prob >= cutoff`. `sigma_t` is the same sum
    /// [`Self::macro_xs_total_urr`] gives, as upstream reads the
    /// flight's `macro_xs().total`.
    pub fn sample_nuclide_urr(
        &self,
        e: f64,
        seed: &mut u64,
        nuclides: &[Nuclide],
        urr_seed: u64,
        cache: &mut NuclideXsCache,
    ) -> usize {
        let sigma_t = self.macro_xs_total_urr(e, nuclides, urr_seed, cache);
        let cutoff = prn(seed) * sigma_t;
        let mut prob = 0.0;
        for (i, c) in self.components.iter().enumerate() {
            prob += c.atom_density * cache.total(&nuclides[c.nuclide_idx], c.nuclide_idx, e, self.temperature_kelvin, urr_seed);
            if prob >= cutoff {
                return i;
            }
        }
        self.components.len() - 1
    }
}

/// **One history's cross-section cache** (gh:#2154), shared by every transport
/// kernel: the per-nuclide micro values ([`NuclideXsCache`]) and the last
/// material sums. Hold one per history and pass it to each lookup.
///
/// Per-history memo of the material cross sections the flight loop asks for
/// (gh:#2154), after OpenMC's `NuclideMicroXS::last_E` / `last_sqrtkT` cache
/// (`src/nuclide.cpp`, `Nuclide::calculate_xs`). Each lookup is a pure
/// function of `(material, E, urr_seed)`, so returning the stored value for an
/// unchanged key is bit-identical to evaluating again; it saves the repeated
/// evaluation on every surface crossing and window split at one energy.
#[derive(Debug, Clone, Default)]
pub struct XsCache {
    /// Per-nuclide values under the material sums (gh:#2154, OpenMC's
    /// `p.neutron_xs`).
    /// The per-nuclide values under the material sums.
    pub nuc: NuclideXsCache,
    total: Option<(usize, u64, u64, f64)>,
    full: Option<(usize, u64, u64, MacroXs)>,
    nu_fission: Option<(usize, u64, u64, (f64, f64))>,
}

impl XsCache {
    pub fn total(&mut self, materials: &[Material], m: usize, e: f64, nuclides: &[Nuclide], urr_seed: u64) -> f64 {
        match self.total {
            Some((km, ke, ks, v)) if km == m && ke == e.to_bits() && ks == urr_seed => v,
            _ => {
                let v = materials[m].macro_xs_total_urr(e, nuclides, urr_seed, &mut self.nuc);
                self.total = Some((m, e.to_bits(), urr_seed, v));
                v
            }
        }
    }

    pub fn full(&mut self, materials: &[Material], m: usize, e: f64, nuclides: &[Nuclide], urr_seed: u64) -> MacroXs {
        match self.full {
            Some((km, ke, ks, v)) if km == m && ke == e.to_bits() && ks == urr_seed => v,
            _ => {
                let v = materials[m].macro_xs_urr(e, nuclides, urr_seed, &mut self.nuc);
                self.full = Some((m, e.to_bits(), urr_seed, v));
                v
            }
        }
    }

    pub fn nu_fission(&mut self, materials: &[Material], m: usize, e: f64, nuclides: &[Nuclide], urr_seed: u64) -> (f64, f64) {
        match self.nu_fission {
            Some((km, ke, ks, v)) if km == m && ke == e.to_bits() && ks == urr_seed => v,
            _ => {
                let v = materials[m].macro_total_nu_fission_urr(e, nuclides, urr_seed, &mut self.nuc);
                self.nu_fission = Some((m, e.to_bits(), urr_seed, v));
                v
            }
        }
    }
}

impl XsCache {
    /// [`Material::sample_nuclide_urr`] of material `m` through this cache.
    pub fn sample_nuclide(&mut self, materials: &[Material], m: usize, e: f64, seed: &mut u64, nuclides: &[Nuclide], urr_seed: u64) -> usize {
        materials[m].sample_nuclide_urr(e, seed, nuclides, urr_seed, &mut self.nuc)
    }
}

/// The URR band variate of nuclide `nuclide_idx` (its index in the global
/// nuclide array) for a neutron whose URR stream seed is `urr_seed`: OpenMC's
/// `future_prn(index_, p.seeds(STREAM_URR_PTABLE))` (`src/nuclide.cpp`,
/// `calculate_urr_xs`). The same neutron at the same energy therefore sees the
/// same band of a nuclide in every material and at every event until its
/// energy changes, when the kernel advances `urr_seed` by the number of
/// nuclides (`physics.cpp`, `advance_prn_seed(data::nuclides.size(), ..)`).
pub fn urr_xi(nuclide_idx: usize, urr_seed: u64) -> f64 {
    let mut s = crate::rng::lcg::future_seed(nuclide_idx as u64, urr_seed);
    prn(&mut s)
}

#[cfg(test)]
mod nuclide_cache_tests {
    use super::*;

    /// gh:#2197: the cache is keyed on energy and temperature, not on the URR
    /// stream, so a second look at the same energy keeps the first band, as
    /// OpenMC's `update_neutron_xs` does.
    #[test]
    fn a_hit_keeps_the_band_drawn_first() {
        let nuc = match Nuclide::from_core("U238") {
            Ok(n) => n,
            Err(e) => panic!("U238 is core data: {e:?}"),
        };
        let mut cache = NuclideXsCache::default();
        let (e, t) = (1.0e3, 293.6);
        let first = cache.total(&nuc, 0, e, t, 1);
        assert_eq!(cache.total(&nuc, 0, e, t, 2).to_bits(), first.to_bits());
        assert_eq!(cache.micro(&nuc, 0, e, t, 2).total.to_bits(), cache.micro(&nuc, 0, e, t, 1).total.to_bits());
        let entry = match &cache.entries[0] {
            Some(en) => *en,
            None => panic!("the entry was just made"),
        };
        assert_eq!(entry.urr_seed, 1);
    }
}
