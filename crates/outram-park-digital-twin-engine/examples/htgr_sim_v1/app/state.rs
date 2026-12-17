//! Shared simulation state carried between the physics threads and the GUI.
//!
//! Two plain-data, `Clone` structs are shared through the engine's
//! [`outram_park_digital_twin_engine::app_scaffold::SharedState`]:
//!
//! - [`HtgrSnapshot`] -- the current scalar plant state (control inputs written
//!   by the GUI, outputs written by the physics thread). Deliberately holds
//!   only `f64` scalars so it is cheap to clone every frame and trivially
//!   `Send + Sync`; the GUI rebuilds engine visual widgets from these scalars
//!   rather than sharing the (non-`Clone`) physics objects across threads.
//! - [`HtgrPlotData`] -- bounded time-history ring buffers for the plot panel,
//!   updated by a separate plot-sampler thread.

/// Maximum number of samples kept in each plot history buffer.
const MAX_PLOT_SAMPLES: usize = 4000;

/// One tracked nuclide's TRISO release state, projected onto the snapshot.
///
/// **Every activity here is per curie of that nuclide's core inventory**, not
/// curies. See [`crate::physics::fission_product_release`] for why no real
/// inventory is derived, and why quoting these as a source term for HTR-10 or
/// any other reactor would be wrong.
///
/// Plain `Copy` scalars so the snapshot stays cheap to clone every frame --
/// the same reason the rest of [`HtgrSnapshot`] is flat.
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(target_arch = "wasm32", serde(bound(deserialize = "")))]
#[derive(Clone, Copy, Debug, Default)]
pub struct NuclideReleaseSnapshot {
    /// Canonical TRISO-ATOPS name, e.g. `"Cs-137"`. Empty before the first
    /// evaluation.
    // See `HtgrSnapshot::stability_class`: skipped on the wire both ways and
    // carried beside the snapshot in `app::Wire`.
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub name: &'static str,
    /// Release rate `R` out of the fuel \[Ci/s per Ci of core inventory\].
    pub release_rate: f64,
    /// Graphite hold-up `G` \[Ci per Ci\]. Zero for the volatiles, which
    /// graphite does not retain.
    pub graphite_activity: f64,
    /// Circulating activity `C` in the primary loop \[Ci per Ci\].
    pub circulating_activity: f64,
    /// Plated-out activity `P` on circuit surfaces \[Ci per Ci\]. Zero for
    /// noble gases, which do not plate out.
    pub plate_out_activity: f64,
    /// Activity held on the helium purification system \[Ci per Ci\]. Zero
    /// for the metals, which the HPS does not scrub.
    pub clean_up_activity: f64,
}

/// How many nuclides the release channel publishes to the snapshot. Matches
/// [`crate::physics::fission_product_release::TRACKED_NUCLIDES`]; a mismatch
/// is a compile error at the projection site rather than a silently truncated
/// table.
pub const TRACKED_RELEASE_NUCLIDES: usize = 5;

/// One receptor's atmospheric dispersion result, projected onto the snapshot.
///
/// **`chi_over_q` is the quotable number**; the per-Ci activity fields are on
/// the release channel's per-curie-of-core-inventory basis ~~*and* per unit of a
/// placeholder leak fraction~~ (**CORRECTED 2026-09-28**: the published ~1 %/day
/// circuit leak is multiplied in, not divided out), so they are a transfer
/// function rather than a consequence. The `_absolute` fields carry the same
/// survey on the absolute (Bq) basis — still not a source term. See [`crate::physics::atmospheric_dispersion`], whose binding
/// scope limit applies: research, education and V&V only, and ~~**no dose
/// quantity of any kind**~~ (**CHANGED 2026-09-29**: the per-nuclide fields
/// feed the Map tab's INDICATIVE dose rate, computed by `buangkok` in
/// `crate::physics::dose_rate` -- never a dose to any real person).
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Copy, Debug, Default)]
pub struct ReceptorSnapshot {
    /// Compass bearing from the release point, degrees clockwise from north.
    pub bearing_deg: f64,
    /// Distance from the release point, metres.
    pub distance_m: f64,
    /// Dilution factor `chi/Q` in s/m^3 -- independent of the source, and
    /// therefore of every inventory and leak-rate input in the chain.
    pub chi_over_q: f64,
    /// **Instantaneous** `chi/Q` at this receptor \[s/m^3\] — the LIVE one.
    ///
    /// # Two chi/Q on one row, deliberately
    ///
    /// [`Self::chi_over_q`] above is the **time-integrated** dilution factor from
    /// `changi::activity::dilution_factors`. It is what the activity columns are
    /// built on, and it refreshes on the dispersion channel's ~~60 s~~ 2 s
    /// throttle (**CORRECTED 2026-09-28**: `DISPERSION_EVALUATION_INTERVAL_S`
    /// is 2.0 since 2026-09-27) because it costs `O(steps x puffs x receptors)` twice over.
    ///
    /// This one is the instantaneous field sampled at the same point, refreshing
    /// with the map at 10 Hz (maintainer direction 2026-09-27: *"sampling
    /// datapoints at those positions in the ring is useful and needs a live
    /// update"*).
    ///
    /// **They are different quantities and will not agree** — one is s/m^3
    /// accumulated over a whole puff run, the other s/m^3 standing at an instant.
    /// Both carry the same units, which is exactly why they are named apart and
    /// why the table labels them.
    ///
    /// This is the one that **does** agree with the map: it comes from the same
    /// kernel and the same puff population the grid is painted from, so a row and
    /// the cell under it are the same number. `DispersionGrid`'s warning that a
    /// cell must not be compared to a table row applies to `chi_over_q`, not to
    /// this.
    pub instantaneous_chi_over_q: f64,
    /// Instantaneous air concentration per tracked nuclide \[Bq/m^3\], each
    /// puff at its emission's stack rate (gh:#400). All zero before the first
    /// evaluation.
    pub instantaneous_air_bq_per_m3_by_nuclide: [f64; TRACKED_RELEASE_NUCLIDES],
    /// Time-integrated air concentration, Bq.s/m^3 per Ci of core inventory.
    /// Not a concentration at any reactor.
    pub air_bq_s_per_m3: f64,
    /// Ground deposition, Bq/m^2 per Ci of core inventory. Dry only --
    /// `changi` does not port wet scavenging, so this is **not** an upper
    /// bound; rain would raise it.
    pub ground_bq_per_m2: f64,
    /// Time-integrated air concentration on the **absolute** basis \[Bq·s/m^3\],
    /// summed over the five tracked nuclides; `NAN` when the absolute arm is
    /// unavailable. Not a concentration at any reactor ~~and never a dose
    /// input~~ (**CHANGED 2026-09-29**: the per-nuclide deposit below is the
    /// ground-shine input of the indicative dose rate; this sum is not).
    pub air_bq_s_per_m3_absolute: f64,
    /// Dry ground deposition on the **absolute** basis \[Bq/m^2\]; `NAN` when
    /// unavailable. Same caveats.
    pub ground_bq_per_m2_absolute: f64,
    /// Dry ground deposition on the absolute basis \[Bq/m^2\] **per tracked
    /// nuclide**, in `TRACKED_NUCLIDES` order; `NAN` when unavailable. Added
    /// 2026-09-29: the map's dose-rate basis turns each nuclide's deposit into
    /// an indicative ground-shine dose rate with that nuclide's own FGR-15
    /// coefficient (see `crate::physics::dose_rate`).
    pub ground_bq_per_m2_absolute_by_nuclide: [f64; TRACKED_RELEASE_NUCLIDES],
}

/// How many receptors the dispersion channel publishes. Matches
/// [`crate::physics::atmospheric_dispersion::RECEPTOR_COUNT`].
pub const DISPERSION_RECEPTORS: usize = 24;

/// Reactivity in pcm from dollars at `beta`: `rho [pcm] = $ x beta x 1e5`.
/// The one conversion the reactivity budget uses, so the panel and its test
/// cannot disagree about it. Pass the KINETICS' beta
/// ([`HtgrSnapshot::kinetics_beta`]) for the budget's terms.
pub fn reactivity_pcm(dollars: f64, beta: f64) -> f64 {
    dollars * beta * 1.0e5
}

/// Scalar snapshot of the HTGR plant, shared between the physics thread (which
/// writes the output fields) and the GUI thread (which writes the control-input
/// fields and reads everything for display).
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(target_arch = "wasm32", serde(bound(deserialize = "")))]
#[derive(Clone, Debug)]
pub struct HtgrSnapshot {
    // --- Control inputs: written by the GUI, read by the physics thread ---
    /// User-commanded **control-rod bank insertion fraction**, `0.0` fully
    /// withdrawn to `1.0` fully inserted.
    ///
    /// This is the control input an operator actually has. Reactivity is a
    /// *consequence* of rod position, not something commanded directly, and is
    /// published back as [`HtgrSnapshot::external_reactivity_dollars`] for
    /// display. The physics clamps out-of-range values at the stops, so an
    /// OPC-UA write cannot inject unbounded reactivity -- see
    /// [`crate::physics::control_rods`].
    ///
    /// The ten HTR-10 rods are ganged as one bank here; an asymmetric pattern
    /// or a stuck rod cannot be represented.
    pub control_rod_insertion_fraction: f64,
    /// User-commanded helium pump mass-flow setpoint \[kg/s\].
    pub helium_flow_setpoint_kg_per_s: f64,
    /// Operator has manually tripped the helium circulator (LOFC).
    ///
    /// Distinct from driving the flow slider to its minimum: the slider is
    /// bounded by the circulator's 0.3 kg/s regulating floor, so it cannot
    /// express a stopped blower. See `physics::Scenario`.
    pub circulator_tripped: bool,
    /// Operator has started the **water-ingress** accident (gh:#401) from the
    /// Map tab. A control input; see `physics::Scenario::WaterIngress`.
    pub water_ingress_triggered: bool,
    /// Operator has started the DLOFC + ATWS accident (gh:#402) from the Map
    /// tab. A control input; see `physics::Scenario::DlofcAtws`.
    pub dlofc_triggered: bool,
    /// Operator has started the design-basis DLOFC (scram at 7.06 s,
    /// 2026-11-26) from the Map tab: the passive decay-heat removal case.
    /// See `physics::Scenario::DlofcScram`.
    pub dlofc_scram_triggered: bool,
    /// DLOFC readouts (gh:#402), `NAN` unless it runs: helium discharged
    /// \[kg\], fraction of the primary gas vented, graphite oxidised \[kg\],
    /// and (since 2026-09-30, #420) the fraction of the primary gas exchanged
    /// with air by the Gao & Shi cavity ventilation.
    pub dlofc_discharged_kg: f64,
    pub dlofc_vented_fraction: f64,
    pub dlofc_graphite_oxidised_kg: f64,
    pub dlofc_air_exchanged_fraction: f64,
    /// Plant seconds since the DLOFC rupture (the accident's own clock),
    /// `NAN` unless a DLOFC runs. Times the Plant page's literature
    /// reference (2026-12-01).
    pub dlofc_elapsed_s: f64,
    /// Water-ingress readouts (gh:#401), `NAN` unless the accident runs:
    /// primary pressure \[MPa\], steam in the primary \[kg\], graphite
    /// gasified \[kg\], H2 and CO mole fractions \[%\], fraction of the
    /// primary gas vented.
    pub ingress_pressure_mpa: f64,
    /// Primary helium pressure \[MPa\]: ~~the design 3.0 MPa, or during a
    /// DLOFC the derived readout `HtgrPlant::primary_pressure` (gh:#2020).
    /// Display only.~~ **since 2026-12-03 (gh:#1721) the modelled state**
    /// (`physics::primary_helium`); the readout survives on the held-pressure
    /// ablation. Drives the schematic's helium fade.
    pub primary_pressure_mpa: f64,
    /// Primary helium inventory \[kg\] (gh:#1721), `NAN` on the
    /// held-pressure ablation.
    pub primary_helium_kg: f64,
    /// Break flow \[kg/s\] while a DLOFC break is open (gh:#1721), `NAN`
    /// otherwise. Net outward: negative while cavity gas flows back in
    /// (the primary below the cavity pressure, since 2026-12-03).
    pub break_flow_kg_s: f64,
    pub ingress_steam_kg: f64,
    pub ingress_graphite_corroded_kg: f64,
    pub ingress_h2_percent: f64,
    pub ingress_co_percent: f64,
    pub ingress_vented_fraction: f64,
    /// Whether the kernel-hydrolysis burst has been evaluated outside its
    /// TECDOC-978 fit (gh:#418); shown on the Map tab.
    pub ingress_hydrolysis_out_of_range: bool,
    /// Whether the feedwater station is in **MANUAL** (`true`) or **AUTO**
    /// (`false`).
    ///
    /// Assembled into a [`crate::physics::secondary_loop::FeedwaterCommand`] by
    /// the physics thread; this snapshot deliberately stays plain scalars so it
    /// is cheap to clone every frame.
    ///
    /// ~~"Defaults to AUTO, which is the behaviour this simulator had before
    /// the mode existed."~~ **CORRECTED 2026-09-22 -- it defaults to `true`,
    /// i.e. MANUAL**, and has since the maintainer change of 2026-08-17 that
    /// moved [`crate::physics::secondary_loop::FeedwaterCommand::default`] to
    /// MANUAL at 10.0 kg/s. Verified by reading the `Default` impl below,
    /// which sets this field `true`.
    pub feedwater_manual: bool,
    /// User-commanded feedwater mass flow \[kg/s\], used only in **MANUAL**.
    ///
    /// While the station is in AUTO the physics thread keeps writing the
    /// *achieved* flow back into this field, so switching to MANUAL picks the
    /// plant up where it is instead of stepping it -- a bumpless transfer. The
    /// physics clamps it to the feed pump's 0.3 to 12.0 kg/s capacity.
    pub feedwater_manual_flow_kg_per_s: f64,
    /// User-commanded **AUTO** steam-generator outlet temperature setpoint
    /// \[K\].
    ///
    /// Held in kelvin because that is the snapshot's convention for every
    /// temperature; the GUI dials it in degrees Celsius, which is what an
    /// operator would use, and converts through `uom` at the widget. The
    /// physics clamps it to 260-540 degC.
    pub feedwater_target_steam_temp_k: f64,
    /// User-commanded condenser back-pressure \[kPa\].
    ///
    /// The **setpoint**, distinct from
    /// [`Self::condenser_pressure_kpa`], which is what the plant is actually
    /// running at after the physics clamps it to 4-30 kPa. Same
    /// command-and-consequence pairing as
    /// [`Self::helium_flow_setpoint_kg_per_s`] against
    /// [`Self::helium_mass_flow_kg_per_s`].
    pub condenser_pressure_setpoint_kpa: f64,

    // --- Kinetics outputs ---
    /// Total reactor thermal power (prompt + delayed) \[MW\].
    pub reactor_power_mw: f64,
    /// Prompt-excursion-layer power \[MW\].
    pub prompt_power_mw: f64,
    /// Delayed-neutron power increment `S*dt` added this step \[MW\].
    pub delayed_power_mw: f64,
    /// Lumped fuel temperature \[K\] -- the kinetics model's own
    /// reactivity-feedback node
    /// ([`crate::physics::kinetics::HtgrKinetics::fuel_temperature`]), kept
    /// separate from [`Self::bed_temperature_k`] by design (see that
    /// method's doc comment on why the closed-form Nordheim-Fuchs node is not
    /// overwritten by the bed's own temperature each step).
    ///
    /// **Prefer [`Self::bed_temperature_k`] for anything compared against a
    /// helium temperature, or for colouring a "how hot is the core"
    /// display.** This node is charged the same coolant heat-removal sink as
    /// the bed; until 2026-08-17 it had no matching decay-heat source (see
    /// [`crate::physics::kinetics::HtgrKinetics::apply_decay_heat`]), so
    /// after a trip it drifted measurably below the bed's real temperature
    /// (**-10.2 K by 300 s post-scram**, measured 2026-08-17). That
    /// divergence, displayed by the schematic's "T_fuel" tag and
    /// reactor-vessel colour instead of [`Self::bed_temperature_k`], was
    /// GitHub issue #22's "totally wrong energy balance" symptom -- not a
    /// violation in the underlying two-phase balance, which stayed correctly
    /// ordered throughout (see
    /// `physics::tests::reproduce_issue_22_scram_cooldown_energy_balance`).
    /// ~~Both the missing source term and the display wiring are now fixed:~~
    /// **CORRECTED 2026-09-28 (gh:#360)** -- true only after a scram. AT POWER
    /// this node does *not* track the bed: it is heated by the full fission
    /// power plus decay heat (the decay-energy share counted twice) and is
    /// never charged the passive RCCS loss, and was measured **234.9 K above
    /// the bed at t = 1500 s** under default commands, growing ~0.12 K/s. The
    /// scram-only statement that follows is the original:
    /// this node tracks the bed within about +0.04 K through the same scram
    /// (see `physics::tests::kinetics_fuel_node_tracks_the_bed_node_after_a_scram`),
    /// but [`Self::bed_temperature_k`] remains the field to read for a
    /// helium-temperature comparison -- this one is for inspecting the
    /// reactivity-feedback path itself.
    /// Use this field only to inspect the reactivity-feedback path itself.
    pub fuel_temperature_k: f64,
    /// Bed-average GRAPHITE temperature of the pebble bed \[K\].
    ///
    /// Distinct from [`Self::fuel_temperature_k`], which is the kinetics
    /// model's lumped fuel node. This is the bed the helium actually flows
    /// through, so it is the one that must exceed the core outlet temperature
    /// — the gas cannot leave hotter than the solid heating it.
    ///
    /// ~~"**Not a peak fuel temperature.** ... this model cannot resolve one,
    /// having a single lumped bed node."~~ **CORRECTED 2026-09-22** -- the
    /// first half stands (this field is still a bed average), but the model
    /// now *does* resolve a kernel: see [`Self::peak_kernel_temperature_k`].
    /// The bed node remains one node; what changed is that the pebble inside
    /// it is resolved.
    pub bed_temperature_k: f64,
    /// Peak fuel-**kernel** temperature \[K\], or `f64::NAN` when the
    /// selected fidelity tier does not resolve one.
    ///
    /// The centre of the hottest UO2 kernel in a core-average pebble -- ~~the
    /// temperature the TRISO release channel
    /// ([`crate::physics::fission_product_release`]) is driven from~~ (since
    /// 2026-09-28 the release channel uses the inventory-averaged kernel, the
    /// SiC layer and the fuelled-zone matrix instead) -- and the one a
    /// fuel-temperature limit applies to. ~~"...the Doppler channel ...
    /// and the TRISO release channel are both driven from"~~ **CORRECTED
    /// 2026-09-28 (gh:#360)**: the Doppler channel
    /// (~~`KernelDopplerChannel`~~, removed 2026-09-28) shared only the
    /// offset above the node; its absolute kernel is
    /// [`Self::fuel_temperature_k`] + offset, which is not displayed and was
    /// measured 236 K above this field at t = 1500 s.
    ///
    /// **CHANGED 2026-09-28 (gh:#360, later the same day).** This field is
    /// now the peak kernel placed on the fuel-bed line by the fuel-to-bed
    /// coupling -- `T_bed + f_peak (T_fuel - T_bed)`, with `T_fuel` the
    /// kinetics fuel node (the inventory-averaged kernel, which is also what
    /// the release channel and the Doppler term now use; ~~the 236 K gap~~
    /// above is gone). It exists on **every** tier (the placeholders are one
    /// node underneath) and during a prompt burst, so ~~"`NAN`, not a fallback
    /// to the bed. The two placeholder fidelity tiers have no kernel"~~ no
    /// longer applies; `NAN` now appears only if the bed has never had a
    /// coupling, which the design-point seed rules out.
    ///
    /// Still the peak kernel of a **core-average** pebble: no power peaking,
    /// no axial or radial shape, no burnup. A real HTR-10 peak-power pebble
    /// runs hotter.
    ///
    /// **CORRECTED 2026-12-01 (gh:#2033):** the paragraph above holds on the
    /// one-node tier only. On the R-Z tier this field is the **hottest R-Z
    /// fuel-zone node** (`RzPorousTier::peak_fuel_temperature`): it carries
    /// the R-Z power shape, and is a zone mean, below that zone's hottest
    /// kernel by the unresolved in-zone profile. [`Self::core_is_rz_tier`]
    /// says which applies, and the panel labels it accordingly.
    pub peak_kernel_temperature_k: f64,
    /// `true` when the plant runs the R-Z core tier (gh:#2033), so the GUI
    /// labels [`Self::peak_kernel_temperature_k`] as the hottest R-Z fuel
    /// zone instead of the kernel of a core-average pebble.
    pub core_is_rz_tier: bool,
    /// `true` once the physics side has written this snapshot at least once
    /// ([`crate::physics::HtgrPlant::write_snapshot`] sets it). Until then
    /// the GUI holds only the opening default, where the fuel fields are
    /// `NAN` because nothing has run yet, not because the tier cannot resolve
    /// them; the panels say "simulator loading…" then (gh:#2101). On the web
    /// the physics runs in a worker and is still being built while the page
    /// draws its first frames.
    pub physics_published: bool,
    /// Running MAXIMUM of [`Self::peak_kernel_temperature_k`] since the plant
    /// was built or **Reset max** (Diagnostics tab) was last pressed \[K\] (gh:#964); `NAN`
    /// until a kernel has been resolved. ~~Shown on the main page as "Peak fuel
    /// (kernel of a core-average pebble)"~~ **MOVED 2026-10-21 (maintainer)**:
    /// shown on the Diagnostics tab with its reset button; the main page now
    /// shows the live [`Self::peak_kernel_temperature_k`]. **Not the core hot spot**, see
    /// [`crate::physics::PeakFuelRecord`] for the recorded gap against Gao &
    /// Shi (2002) and gh:#965 for the shape function that would close it.
    pub peak_kernel_max_k: f64,
    /// Plant time at which [`Self::peak_kernel_max_k`] was reached \[s\], `NAN` if none.
    pub peak_kernel_max_time_s: f64,
    /// Operator request to restart the peak-fuel maximum from the current
    /// value, consumed (and cleared) by the physics thread like
    /// [`Self::trip_reset_requested`]. Plant reset does not need it: a new
    /// plant starts with an empty record.
    pub peak_fuel_reset_requested: bool,
    /// The coefficient set the operator chose (gh:#1740); the physics
    /// thread sends it to the plant when it changes.
    pub coefficient_set: crate::physics::coefficient_set::CoefficientSet,
    /// The kernel's rise above the bed node \[K\] -- `peak_kernel - bed`,
    /// `NAN` when unresolved. Published separately because it is the quantity
    /// the Doppler channel's reactivity is proportional to, and it is far more
    /// legible on a trend plot than two nearly-equal absolute temperatures.
    pub kernel_offset_k: f64,
    /// Reactivity worth of the **fuel (kernel) channel** \[$\],
    /// `alpha_fuel (T_f - T_f,ref) / beta` on the fuel node.
    ///
    /// ~~"This is the *additional* feedback the 2026-09-22 rewiring supplies;
    /// the graphite share stays inside the closed-form prompt layer and is not
    /// separately reportable."~~ **CHANGED 2026-09-28 (gh:#360)** -- the fuel
    /// node is the kernel now, so this is the whole fuel share of the
    /// isothermal coefficient (inside the closed form), and the graphite share
    /// is the separate moderator channel on the bed. Zero at the rated design
    /// point by construction. See [`crate::physics::kinetics::FeedbackSplit`].
    pub kernel_doppler_dollars: f64,
    /// Summed circulating activity across the tracked nuclides, **per curie of
    /// core inventory** \[Ci/Ci\].
    ///
    /// **Not a curie figure for any reactor.** The release channel runs on a
    /// unit-inventory basis and derives no inventory -- see
    /// [`crate::physics::fission_product_release`] for why that refusal is
    /// deliberate. Useful as a trend line that rises when the fuel gets
    /// hotter; read the Map tab's table for the per-nuclide breakdown.
    pub release_circulating_ci_per_ci: f64,
    /// Kernel temperature the release channel's most recent evaluation was
    /// taken at \[K\], `NAN` before the first evaluation.
    ///
    /// Published so a reader can see that the release numbers on screen were
    /// produced at a temperature that may be up to
    /// [`crate::physics::fission_product_release::RELEASE_EVALUATION_INTERVAL_S`]
    /// old, rather than assuming they track the live kernel exactly.
    pub release_evaluated_at_kernel_k: f64,
    /// Per-nuclide TRISO release, on the unit-inventory basis. See
    /// [`NuclideReleaseSnapshot`]; drawn as a table by the **Map** tab.
    pub release: [NuclideReleaseSnapshot; TRACKED_RELEASE_NUCLIDES],

    // --- Resolved pebble interior (the Map tab's drill-down) ---
    /// Pebble outer-surface temperature \[K\], `NAN` when unresolved.
    ///
    /// These four fields plus [`Self::peak_kernel_temperature_k`] are the
    /// **solved** profile from `tampines`'s two-zone pebble, published in full
    /// rather than left to the GUI to interpolate. A drawn interior that was
    /// interpolated between two endpoints would be a picture of a pebble
    /// rather than a readout of one, which this crate's "derive it from the
    /// physics, never hardcode it" rule forbids -- and it would hide exactly
    /// the non-linearity (the unfuelled shell carrying heat it does not
    /// generate) that resolving the pebble exists to capture.
    ///
    /// Note the ordering these must satisfy:
    /// `surface < zone boundary < centre < SiC < kernel`.
    pub pebble_surface_k: f64,
    /// Fuelled-zone / unfuelled-shell boundary temperature \[K\], `NAN` when
    /// unresolved. The 5 mm shell conducts the whole pebble's heat and
    /// generates none of its own, so the drop across it is pure resistance.
    pub pebble_zone_boundary_k: f64,
    /// Pebble matrix centre temperature \[K\], `NAN` when unresolved. The
    /// hottest point of the *graphite*, but not of the fuel.
    pub pebble_centre_k: f64,
    /// SiC outer-face temperature of the hottest coated particle \[K\],
    /// `NAN` when unresolved.
    ///
    /// Published because **this** is the temperature that physically governs
    /// SiC fission-product retention, while
    /// [`crate::physics::fission_product_release`] hands TRISO-ATOPS the
    /// *kernel* temperature for the silver breakthrough model, following
    /// upstream. Showing both side by side makes that conservatism visible
    /// instead of buried: SiC runs cooler than the kernel, so using the kernel
    /// **over-states** silver release.
    pub particle_sic_k: f64,

    // --- Atmospheric dispersion (Gaussian puff) ---
    /// One entry per receptor, ordered distance-major then compass sector.
    /// All-zero before the first dispersion evaluation.
    pub receptors: [ReceptorSnapshot; DISPERSION_RECEPTORS],
    /// INDICATIVE dose integrated at each receptor since plant start, in the
    /// same order as [`Self::receptors`] (gh:#470, 2026-10-01). Research and
    /// education only, not a dose to any real person -- see
    /// [`crate::physics::tede_accumulator`] for the pathways it does and does
    /// not include.
    pub tede: crate::physics::tede_accumulator::TedeSnapshot,
    /// The evaluated field the Map tab paints, per cell, row-major and
    /// **north-up** so it can be drawn straight down the screen, **in the
    /// basis [`Self::dispersion_grid_weighting`] names** (gh:#400; ~~always
    /// `chi/Q` s/m^3~~ until 2026-09-29).
    ///
    /// `f32`, not `f64`: this exists to drive a colour ramp, and the snapshot
    /// is cloned every frame. Empty until the first dispersion run.
    pub dispersion_grid: Vec<f32>,
    /// The plant's control volumes, links and pressure-boundary components,
    /// from the assembled plant on every publish (gh:#1718): what the
    /// Control volumes tab draws and the fault tree checks against. Empty
    /// until the first publish.
    pub control_volumes: crate::physics::control_volumes::CvSnapshot,
    /// The basis [`Self::dispersion_grid`] was summed in.
    pub dispersion_grid_weighting: crate::physics::atmospheric_dispersion::FieldWeighting,
    /// Cells per side of [`Self::dispersion_grid`].
    pub dispersion_grid_cells: usize,
    /// Half-width of the square the grid covers \[m\].
    pub dispersion_grid_half_width_m: f64,
    /// The **plume clock** [`Self::dispersion_grid`] was evaluated at \[s\]:
    /// plant time plus [`Self::plume_clock_offset_s`]. `NAN` before the first
    /// field.
    ///
    /// Published separately from [`Self::sim_time_s`] precisely because the
    /// two can differ -- the operator can run the plume ahead of the plant.
    /// The Map tab shows both. See
    /// [`crate::physics::atmospheric_dispersion::MapFieldRequest`] for what a
    /// displaced plume clock must never be read as.
    ///
    /// ~~"for why that is exact for the field"~~ **CORRECTED 2026-09-27.** It
    /// is not exact. Since gh:#344 the field is a **marched** Lagrangian puff
    /// population, so a clock ahead of the plant has been marched under the
    /// wind currently in force -- an extrapolation under "this wind held" --
    /// and a clock moved *backwards* has had the population cleared and
    /// re-marched from the stack, because the march is not invertible.
    pub dispersion_grid_time_s: f64,
    /// Cells per side the Map tab is asking the dispersion field for.
    ///
    /// A **control input**: ~~the GUI writes the map square's width in physical
    /// screen pixels, so the field is evaluated once per pixel and the map is
    /// a readout everywhere it paints rather than a mosaic of interpolated
    /// boxes (maintainer, 2026-09-25).~~ **CHANGED 2026-10-01 (maintainer: a
    /// bigger map must not do more physics):** the GUI writes the fixed
    /// `map_tab::MAP_REQUESTED_CELLS`, and each cell is drawn as a crisp
    /// block however large the map is. The physics clamps it to what this
    /// host can afford -- see
    /// [`crate::physics::atmospheric_dispersion::max_grid_cells`] -- so an
    /// oversized request costs a coarser map, never a missed tick.
    pub map_field_cells_requested: usize,
    /// The basis the Map tab shows, so the physics sums the field in it with
    /// each puff at its emission's rate (gh:#400). A control input. Opens
    /// on `DoseRateUsvPerH`, matching the tab's default basis (2026-10-01).
    pub map_field_weighting: crate::physics::atmospheric_dispersion::FieldWeighting,
    /// How far ahead of the plant clock the operator has run the **plume**
    /// clock \[s\] -- the Map tab's fast-forward.
    ///
    /// A **control input**, written by the GUI's jump buttons. It moves the
    /// dispersion field only. The plant, the release channel and the receptor
    /// table stay on the plant clock, because those depend on the source and
    /// the plant genuinely cannot skip time, whereas the field does not depend
    /// on the source at all and so can be moved without the plant computing
    /// the interval.
    ///
    /// ~~"so evaluating it later is the same closed form at a later
    /// argument"~~ **CORRECTED 2026-09-27**: the field is now a marched puff
    /// population with history, so a positive offset is marched under the
    /// current wind (an extrapolation, not an exact evaluation) and a negative
    /// one clears and restarts the population. The Map tab states both at the
    /// buttons; see
    /// [`crate::physics::atmospheric_dispersion::MapFieldRequest::plume_clock_offset`].
    pub plume_clock_offset_s: f64,
    /// Operator wind speed, m/s, driving the dispersion model.
    ///
    /// A **control input**: written by the GUI, read by the physics thread,
    /// never written back (see `HtgrPlant::write_snapshot`). Grouped with the
    /// dispersion outputs rather than with the other controls because it is
    /// only meaningful beside them.
    pub wind_speed_m_per_s: f64,
    /// Operator wind direction, **the direction the wind blows FROM**, degrees
    /// clockwise from north -- the meteorological convention. A plume travels
    /// towards the opposite bearing; the convention is spelled into the field
    /// name because that inversion is the classic sign error in a dispersion
    /// display.
    pub wind_from_deg: f64,
    /// Pasquill stability class letter that ran, empty before the first
    /// evaluation.
    // `&'static str` cannot be deserialised: serde would need the borrow to
    // outlive the input, and changing the type to `Cow` would cost `Copy` on
    // the arrays that hold these. The browser demo therefore skips it on the
    // wire BOTH ways and carries the value beside the snapshot, in
    // `app::Wire`. Skipping only one direction would desync postcard, which
    // is not self-describing.
    #[cfg_attr(target_arch = "wasm32", serde(skip))]
    pub stability_class: &'static str,
    /// Plant time of the most recent dispersion evaluation, seconds; `NAN`
    /// before the first.
    pub dispersion_evaluated_at_s: f64,
    /// Release rate to atmosphere, **per-Ci** basis \[Bq/s per Ci of core
    /// inventory\], summed over the tracked nuclides. Instantaneous `chi/Q`
    /// × this is the map's per-Ci concentration. `NAN` before the first run.
    pub dispersion_source_rate_per_ci_bq_per_s: f64,
    /// Release rate to atmosphere, **absolute** basis \[Bq/s\], summed over
    /// the tracked nuclides; `NAN` before the first run or when the absolute
    /// arm is unavailable. Instantaneous `chi/Q` × this is the map's default
    /// field, an instantaneous air concentration \[Bq/m^3\].
    pub dispersion_source_rate_absolute_bq_per_s: f64,
    /// The absolute release rate to atmosphere **per tracked nuclide**
    /// \[Bq/s\], in `TRACKED_NUCLIDES` order; `NAN` before the first run or
    /// for a nuclide without a published inventory. Added 2026-09-29 for the
    /// map's dose-rate basis (`crate::physics::dose_rate`): instantaneous
    /// `chi/Q` × one entry is that nuclide's live air concentration.
    pub dispersion_source_rate_absolute_by_nuclide_bq_per_s: [f64; TRACKED_RELEASE_NUCLIDES],
    /// Whether the reactor protection system is armed.
    ///
    /// **Defaults to `false`** by maintainer decision on 2026-08-12, so the
    /// steam generator can be studied without a trip cutting the transient
    /// short. With it off, a full rod withdrawal exposes +16.45 $ with nothing
    /// to terminate it. The steam side is still bounded by the second-law cap
    /// in [`crate::physics::secondary_loop`], so that is a runaway rather than
    /// a crash.
    pub rps_enabled: bool,
    /// Operator request to clear a latched trip, consumed by the physics
    /// thread.
    ///
    /// A request rather than a direct write, because the protection system
    /// lives on the physics thread: clearing
    /// [`HtgrSnapshot::trip_reason`] from the GUI would be overwritten by the
    /// next physics step, which republishes the still-latched trip. The physics
    /// thread takes this flag, resets the protection system, and clears it.
    pub trip_reset_requested: bool,
    /// Whether the reactor protection system has tripped, and why.
    ///
    /// `None` while healthy. Latched once set -- see
    /// [`crate::physics::protection::ReactorProtectionSystem`]. The GUI shows a
    /// banner and a reset control when this is `Some`.
    pub trip_reason: Option<crate::physics::protection::TripReason>,
    /// How far the scram has driven the rod bank in, `0.0..=1.0`.
    ///
    /// This is the PROTECTION SYSTEM's demand, not the operator's command. The
    /// rods actually move to the deeper of the two.
    pub scram_insertion_fraction: f64,
    /// External reactivity resulting from the current rod position \[dollars\].
    ///
    /// **Derived, not commanded.** Published by the physics thread from
    /// [`HtgrSnapshot::control_rod_insertion_fraction`] so the GUI can show the
    /// operator what their rod position bought them. Writing to it does
    /// nothing -- the physics recomputes it from rod position every step.
    pub external_reactivity_dollars: f64,
    /// Reactivity margin \[dollars\].
    pub reactivity_margin_dollars: f64,
    /// **Reactivity budget** (2026-09-29), every term in the KINETICS' own
    /// dollars, read straight off `HtgrKinetics` -- the panel re-derives
    /// nothing. External (rods, after any scram demand) \[$\].
    pub budget_external_dollars: f64,
    /// Fuel (Doppler) feedback \[$\].
    pub budget_fuel_dollars: f64,
    /// Moderator (bed graphite) feedback \[$\].
    pub budget_moderator_dollars: f64,
    /// Xenon \[$\] (zero while the xenon channel is off).
    pub budget_xenon_dollars: f64,
    /// Net: the sum the kinetics integrate \[$\].
    pub budget_net_dollars: f64,
    /// The `beta` the kinetics convert those dollars with (dimensionless);
    /// since 2026-09-29 the same as [`Self::delayed_neutron_fraction_pcm`]
    /// / 1e5 (one beta, gh:#387).
    pub kinetics_beta: f64,
    /// Effective total delayed-neutron fraction \[pcm\].
    pub delayed_neutron_fraction_pcm: f64,

    // --- Primary helium loop outputs ---
    /// Core inlet helium temperature \[K\].
    pub core_inlet_temp_k: f64,
    /// Core outlet helium temperature \[K\] -- the helium leaving the bed
    /// (its fluid node). Since 2026-09-29 (gh:#391) no longer a lagged value.
    pub core_outlet_temp_k: f64,
    /// Hot-duct CV helium temperature \[K\] -- the hot-gas plenum and hot gas
    /// duct, i.e. the steam generator's helium inlet (gh:#391, 2026-09-29).
    pub hot_duct_temp_k: f64,
    /// Helium mass flow \[kg/s\].
    pub helium_mass_flow_kg_per_s: f64,
    /// Helium flow the schematic's tracers move with \[kg/s\] (gh:#2020):
    /// the loop flow while the circulator runs, and **zero while it is
    /// tripped**, when [`Self::helium_mass_flow_kg_per_s`] is only the
    /// model's numerical floor (not a flow) and the helium would move by
    /// natural circulation alone, which this model does not resolve.
    pub helium_tracer_flow_kg_per_s: f64,
    /// Steam-generator duty **leaving the helium** \[MW\], `m_dot (h_in -
    /// h_out)` on the helium side. ~~"IHX duty transferred to the secondary
    /// loop"~~ **CORRECTED 2026-09-29**: `write_snapshot` fills this from the
    /// helium side; what the water absorbs is [`Self::sg_secondary_duty_mw`].
    pub ihx_duty_mw: f64,
    /// Steam-generator duty **entering the water/steam** \[MW\]. Differs from
    /// [`Self::ihx_duty_mw`] by the tube metal's stored-energy rate.
    pub sg_secondary_duty_mw: f64,
    /// Helium-side IHX outlet temperature \[K\] -- ~~what the core inlet
    /// relaxes toward once the return transport lag has played out~~
    /// **CORRECTED 2026-09-29**: the inflow to the ~~cold-return CV, whose own
    /// state is the core inlet~~ cold-duct CV (2026-10-01 split; the
    /// RPV-annuli CV downstream of it is the core inlet) (the 8 s lag was
    /// deleted, gh:#392).
    pub ihx_outlet_temp_k: f64,
    /// **Whole-loop** helium residence time \[s\] (`M_inventory/m_dot`, about
    /// ~~49 s at rated flow since gh:#403~~ 43 s at rated flow since gh:#1721's
    /// sourced volumes, 2026-12-03) -- a panel readout only.
    /// ~~driving the primary flow tracers in the schematic~~ **CORRECTED
    /// 2026-10-01**: one loop-wide time made every drawn run, including a
    /// 3 m duct, take ~49 s to cross. Each drawn run now uses its own transit
    /// time, the fields below.
    pub helium_residence_time_s: f64,
    /// Hot-duct CV residence time \[s\], `M_h/m_dot` -- the hot pipe, the
    /// hot-gas plenum and the SG centre riser's tracers.
    pub hot_duct_residence_time_s: f64,
    /// Cold-duct CV residence time \[s\], `M_d/m_dot` -- the coaxial duct's
    /// cold annulus (and the undimensioned SG-side cold legs, which share it).
    pub cold_duct_residence_time_s: f64,
    /// RPV-annuli CV residence time \[s\], `M_r/m_dot` -- the downcomer and
    /// the top cold plenum.
    pub rpv_annuli_residence_time_s: f64,
    /// Transit time up the 20 riser boreholes \[s\], `M_riser/(f_riser
    /// m_dot)` from the published borehole volume.
    pub riser_residence_time_s: f64,
    /// Transit time across the SG helium shell side \[s\], from the
    /// exchanger's own helium array mass.
    pub sg_shell_residence_time_s: f64,
    /// Transit time through the SG tube side \[s\], the exchanger's own
    /// water/steam array mass over the secondary flow -- the coil tracers.
    pub sg_tube_residence_time_s: f64,
    /// Frictional pressure drop around the whole helium loop \[kPa\]: the KTA
    /// pebble-bed term plus the published non-bed component sum.
    pub primary_pressure_drop_kpa: f64,
    /// The **pebble-bed** part of that drop alone \[kPa\], evaluated from the
    /// KTA packed-bed friction correlation at the live helium density and
    /// viscosity. Surfaced separately because it is the one hydraulic quantity
    /// in this model that is a real correlation result rather than a carried
    /// published figure.
    pub bed_pressure_drop_kpa: f64,
    /// Circulator shaft power \[MW\] -- delivered to the helium in the
    /// ~~cold-return~~ cold-duct (2026-10-01) CV since 2026-09-29 (gh:#392).
    pub circulator_power_mw: f64,
    /// Passive decay-heat loss from the bed to the reflector \[MW\].
    /// `NAN` on the R-Z tier (gh:#2033), whose bed-to-reflector conduction is
    /// internal to its mesh.
    pub passive_heat_loss_mw: f64,
    /// Heat leaving the plant to the RCCS \[MW\] (gh:#2033): the passive
    /// path's RPV-to-RCCS duty on the one-node tier; the R-Z core's RPV side
    /// wall plus both heads on the R-Z tier.
    pub heat_to_rccs_mw: f64,
    /// R-Z tier only (gh:#2033; `NAN` otherwise): the fuel-zone node of the
    /// heated cell nearest the axis at the bed's mid-height \[K\].
    pub centre_fuel_k: f64,
    /// R-Z tier only (gh:#2033; `NAN` otherwise): in-vessel natural
    /// circulation, the upward gas flow across the bed's mid-height \[kg/s\].
    pub bed_upflow_kg_per_s: f64,
    /// Heat the side reflector gives the helium rising through its channels
    /// \[MW\] (gh:#397) -- enters the ~~cold-return~~ RPV-annuli (2026-10-01) CV.
    pub riser_heat_mw: f64,
    /// Lumped side-reflector temperature \[K\] (passive path node).
    pub reflector_temp_k: f64,
    /// Lumped reactor-pressure-vessel temperature \[K\] (passive path node).
    pub rpv_temp_k: f64,
    /// **Plant energy ledger, cumulative since construction \[J\]** (gh:#394):
    /// fission (prompt) + decay heat deposited in the fuel.
    pub energy_source_j: f64,
    /// Cumulative change in energy stored in every lumped CV \[J\]: fuel
    /// node, bed graphite, bed void helium, hot-duct, cold-duct and
    /// RPV-annuli CVs (~~cold-return CV~~, split 2026-10-01),
    /// reflector and RPV. (The steam generator's arrays are outside it; the
    /// ledger's boundary on that side is the helium stream.)
    pub energy_stored_j: f64,
    /// Cumulative enthalpy handed from the helium to the steam generator \[J\].
    pub energy_to_steam_generator_j: f64,
    /// Cumulative heat to the RCCS \[J\].
    pub energy_to_rccs_j: f64,
    /// Cumulative circulator work delivered to the helium \[J\].
    pub energy_circulator_work_j: f64,
    /// Cumulative residual ~~`source + work - stored - to SG - to RCCS`~~
    /// `source + work - stored - to SG - to RCCS - other boundary` \[J\]
    /// (gh:#1721).
    pub energy_residual_j: f64,
    /// Cumulative net outflow through the ledger's other boundary terms
    /// \[J\] (gh:#1721): chemistry absorbed + the R-Z core-gas split + the
    /// break and relief enthalpy - the steam generator's shell gas into the
    /// plant. Zero in normal operation before gh:#1721.
    pub energy_other_boundary_j: f64,
    /// Helium isobaric specific heat \[J/(kg K)\] at the current bulk mean
    /// temperature, from the real EOS -- shown so the operator can see the
    /// property is evaluated live rather than frozen.
    pub helium_cp_j_per_kg_k: f64,

    // --- Secondary steam loop outputs ---
    /// Live steam pressure \[MPa\].
    pub steam_pressure_mpa: f64,
    /// Steam-generator steam outlet temperature \[K\].
    pub sg_steam_outlet_temp_k: f64,
    /// Steam-generator / turbine-inlet steam specific enthalpy \[J/kg\], kept
    /// so the schematic can rebuild the exact `HemSteamCv` state the visual
    /// widgets colour by (the snapshot itself stays scalar-only).
    pub steam_enthalpy_j_per_kg: f64,
    /// Turbine inlet steam temperature \[K\].
    pub turbine_inlet_temp_k: f64,
    /// Turbine mechanical power \[MW\].
    pub turbine_power_mw: f64,
    /// Steam quality at the turbine exhaust \[0, 1\].
    pub steam_quality_after_turbine: f64,
    /// Condenser back-pressure \[kPa\].
    pub condenser_pressure_kpa: f64,
    /// Secondary (feedwater/steam) mass flow \[kg/s\], as moved by the
    /// feedwater controller.
    pub secondary_mass_flow_kg_per_s: f64,
    /// **Whole-piping** secondary residence time \[s\] (`m/m_dot`) -- a panel
    /// readout. ~~driving the steam-line flow tracers in the schematic~~
    /// **CORRECTED 2026-10-01**: each secondary run now has its own transit
    /// time (the three fields below).
    ///
    /// Built from the secondary **piping** inventory, not a plant water
    /// inventory -- see
    /// [`crate::physics::secondary_loop::SteamSecondaryLoop::piping_inventory`]
    /// for why the distinction is what makes these tracers move at all.
    pub secondary_residence_time_s: f64,
    /// Main steam line transit time \[s\], `M_line/m_dot` at the SG outlet
    /// state (2026-10-01).
    pub main_steam_line_residence_time_s: f64,
    /// Turbine exhaust duct transit time \[s\] at the turbine outlet state.
    pub exhaust_duct_residence_time_s: f64,
    /// Condensate/feedwater line transit time \[s\] at the condensate state
    /// -- shared by the drawn condensate and feed segments (one line).
    pub feedwater_line_residence_time_s: f64,
    /// Water/steam mass held in the secondary piping \[kg\] -- the numerator of
    /// [`Self::secondary_residence_time_s`].
    ///
    /// Surfaced so the diagnostics panel can show *why* the tracer speed is
    /// what it is, rather than leaving a residence time with no visible cause.
    pub secondary_piping_inventory_kg: f64,
    /// Feedwater specific enthalpy \[J/kg\] -- condensate plus real feed-pump
    /// work, not a fixed constant.
    pub feedwater_enthalpy_j_per_kg: f64,
    /// Condensate (hotwell saturated-liquid) specific enthalpy \[J/kg\], the
    /// cold end of the cycle the feed pump lifts from.
    pub condensate_enthalpy_j_per_kg: f64,
    /// Feed-pump power \[MW\].
    pub feed_pump_power_mw: f64,
    /// Net cycle power \[MW\]: turbine output less feed-pump work.
    pub net_cycle_power_mw: f64,
    /// Heat rejected in the condenser \[MW\].
    pub condenser_duty_mw: f64,
    /// Cooling-water outlet temperature from the condenser \[K\].
    pub cooling_water_outlet_temp_k: f64,

    // --- Turbine-generator shaft outputs ---
    /// Turbine-generator shaft angular velocity \[rad/s\].
    ///
    /// **Computed by a torque balance**, not an animation constant: it is the
    /// state of [`crate::physics::turbine_generator::TurbineGeneratorShaft`],
    /// driven by the secondary loop's enthalpy-drop power against the
    /// generator's electrical reaction torque. The schematic rebuilds the
    /// generator model from this scalar and hands it to `TurbineVisual`, whose
    /// rotor phase is `theta = omega * t`.
    ///
    /// **Read the module docs before quoting it.** The machine is *islanded*
    /// (fixed resistive load, no governor, no AVR), so its speed follows the
    /// square root of load; a grid-connected machine would instead be pinned at
    /// synchronous speed. And the load was sized at the machine's rated point,
    /// which is why the speed lands near synchronous at full load -- the model
    /// does not independently predict 3000 rpm.
    pub shaft_speed_rad_per_s: f64,
    /// The same shaft speed in rpm, for display.
    pub shaft_speed_rpm: f64,
    /// Three-phase electrical power delivered into the generator's resistive
    /// load \[MW\].
    ///
    /// Distinct from [`Self::turbine_power_mw`], which is the *mechanical*
    /// enthalpy-drop power at the coupling. At steady state this is the
    /// generator efficiency times that; during a transient the difference is
    /// what accelerates or decelerates the rotor.
    pub generator_electrical_power_mw: f64,
    /// Turbine-generator rating \[MW\] -- the design-point shaft power the
    /// electrical load and rotor inertia were sized against. An **illustrative
    /// balance-of-plant figure**, not an HTR-10 turbine-generator rating.
    pub generator_rating_mw: f64,

    // --- Diagnostics ---
    /// Steam-temperature control error \[K\] (`T_setpoint - T_steam`) seen by
    /// the feedwater PI trim. Near zero means the controller is holding
    /// setpoint; a persistent non-zero value means it is on a pump stop.
    pub steam_temperature_error_k: f64,
    /// Feedwater PI controller output (dimensionless). A large magnitude
    /// while the pump sits on a stop is the visible symptom of integrator
    /// windup -- the chem-eng controller has no anti-windup.
    pub feedwater_controller_output: f64,

    /// Fission-product decay-heat power \[MW\]. Non-zero after a trip -- this
    /// is what keeps heating the graphite once the chain reaction stops.
    pub decay_heat_mw: f64,
    /// Core THERMAL power \[MW\]: the promptly-released fission power plus
    /// decay heat. This, not the fission power, is what the pebble bed
    /// absorbs.
    pub core_thermal_power_mw: f64,

    /// Accumulated simulation time \[s\].
    pub sim_time_s: f64,
    /// Simulated seconds the physics thread has achieved per wall-clock second
    /// since it started.
    ///
    /// `1.0` is real time. `None` before the first tick -- reporting a ratio
    /// before one has been measured is the silent misinformation this field
    /// exists to replace. Published by the physics thread from
    /// [`RealTimePacer`](outram_park_digital_twin_engine::app_scaffold::RealTimePacer);
    /// writing to it does nothing.
    ///
    /// It is a **sim-clock rate**, not a frame rate: a low value means the
    /// plant model is not keeping up with wall clock, and says nothing about
    /// how smoothly the window is painting. Being cumulative it is steady but
    /// slow to react, so [`Self::real_time_deficit_s`] is the better read on a
    /// slowdown that has just started.
    pub real_time_ratio: Option<f64>,
    /// How far the plant clock is behind wall clock \[s\].
    ///
    /// Zero when the simulator is keeping up. The pacer works a deficit off by
    /// not sleeping, so a transient stall shows here and then decays; a
    /// deficit that keeps growing means the plant model is persistently more
    /// expensive than its tick budget.
    pub real_time_deficit_s: f64,
    /// Whether the physics thread is measurably behind real time.
    ///
    /// Set when [`Self::real_time_deficit_s`] exceeds the pacer's tolerance.
    /// The schematic shows the shortfall when this is true, because a simulator
    /// that has quietly dropped to half speed while still reading "seconds" on
    /// its clock is misleading.
    pub behind_real_time: bool,
    /// Wall time the last tick's WORK took \[s\]: the plant step(s), not the
    /// sleep after them. `NAN` until a tick has been measured. With
    /// [`Self::tick_simulated_s`] it says how fast the model COULD run, the
    /// CIET simulator's "could run at" (2026-10-27, maintainer: "put the
    /// realtime indicator like the ciet educational simulator").
    pub tick_compute_s: f64,
    /// Plant time the last tick advanced \[s\]: one 0.1 s step, or a
    /// fast-forward burst's total.
    pub tick_simulated_s: f64,

    /// Operator request to run the plant clock faster than real time --
    /// written by the GUI, read by the physics thread each tick.
    ///
    /// **What this does and does not change.** It never touches the plant
    /// timestep ([`crate::physics::PLANT_TIMESTEP_S`], the one step size
    /// every test and sub-model in this simulator is derived from -- see
    /// that constant's doc comment on why a second, independent step size is
    /// exactly the class of bug this workspace has been bitten by before).
    /// What it changes is how many [`crate::physics::HtgrPlant::step`] calls
    /// the physics thread makes, and how long it sleeps, between one publish
    /// of [`HtgrSnapshot`] and the next -- see
    /// `app::start_simulation`'s physics-thread closure. Same pattern as
    /// `ciet_educational_simulator_v2`'s fast-forward checkbox
    /// (`fast_forward_settings_turned_on`): a bool the GUI writes, the
    /// physics thread reads once per tick, and a short floor sleep even
    /// while set so the checkbox stays responsive to being switched off and
    /// the physics thread never spins at 100% CPU uncontrolled.
    ///
    /// Defaults to `false` -- the simulator opens paced to real time, as it
    /// always has.
    pub fast_forward_enabled: bool,
}

/// The feedwater demand `physics::secondary_loop::FeedwaterCommand::default()`
/// carries, in kg/s, or the pump's minimum if that default is ever changed to
/// AUTO.
///
/// Reads the physics default rather than restating a number, so the GUI's
/// opening demand cannot drift away from the plant's the way it did before
/// 2026-09-22. If the default is switched back to AUTO the MANUAL slider needs
/// *some* opening value, and the pump's own floor is the only non-invented
/// choice available.
fn default_feedwater_manual_flow_kg_per_s() -> f64 {
    use uom::si::mass_rate::kilogram_per_second;
    match crate::physics::secondary_loop::FeedwaterCommand::default() {
        crate::physics::secondary_loop::FeedwaterCommand::Manual { mass_flow_demand } => {
            mass_flow_demand.get::<kilogram_per_second>()
        }
        crate::physics::secondary_loop::FeedwaterCommand::Auto { .. } => {
            crate::physics::secondary_loop::MIN_SECONDARY_FLOW_KG_PER_S
        }
    }
}

impl HtgrSnapshot {
    /// The live trend log's columns (`outram_park_digital_twin_engine::
    /// trend_log`, maintainer 2026-12-01), after `sim_time_s`, in
    /// [`Self::trend_row`]'s order: the power and heat balance, every core
    /// temperature, the flow and pressure, the rods and the DLOFC discharge.
    /// Temperatures in K, as the snapshot stores them.
    pub const TREND_COLUMNS: [&'static str; 23] = [
        "fission_mw",
        "decay_heat_mw",
        "passive_heat_loss_mw",
        "riser_heat_mw",
        "sg_secondary_duty_mw",
        "fuel_node_k",
        "bed_k",
        "peak_kernel_k",
        "core_inlet_k",
        "core_outlet_k",
        "reflector_k",
        "rpv_k",
        "helium_flow_kg_s",
        "helium_tracer_flow_kg_s",
        "primary_pressure_mpa",
        "rod_insertion",
        "scram_insertion",
        "dlofc_discharged_kg",
        "rccs_mw",
        "centre_fuel_k",
        "bed_upflow_kg_s",
        "primary_helium_kg",
        "break_flow_kg_s",
    ];

    /// One trend-log row, matching [`Self::TREND_COLUMNS`].
    pub fn trend_row(&self) -> [f64; 23] {
        [
            self.reactor_power_mw,
            self.decay_heat_mw,
            self.passive_heat_loss_mw,
            self.riser_heat_mw,
            self.sg_secondary_duty_mw,
            self.fuel_temperature_k,
            self.bed_temperature_k,
            self.peak_kernel_temperature_k,
            self.core_inlet_temp_k,
            self.core_outlet_temp_k,
            self.reflector_temp_k,
            self.rpv_temp_k,
            self.helium_mass_flow_kg_per_s,
            self.helium_tracer_flow_kg_per_s,
            self.primary_pressure_mpa,
            self.control_rod_insertion_fraction,
            self.scram_insertion_fraction,
            self.dlofc_discharged_kg,
            self.heat_to_rccs_mw,
            self.centre_fuel_k,
            self.bed_upflow_kg_per_s,
            self.primary_helium_kg,
            self.break_flow_kg_s,
        ]
    }
}

impl Default for HtgrSnapshot {
    /// The **first frame only**: the physics thread overwrites every output
    /// field on its first tick, roughly one `PHYSICS_TICK` (100 ms) after the
    /// window opens.
    ///
    /// These are set at the plant's nominal operating point rather than at
    /// zero so the opening frame is not misleading -- a schematic that flashes
    /// a 573 K isothermal core before jumping to the real state reads as a
    /// fault. The values are the published HTR-10 phase-one operating
    /// conditions (IAEA-TECDOC-1382): 10 MWth, 4.3 kg/s of helium at
    /// 250 degC in / 700 degC out, main steam 4.0 MPa at 440 degC and
    /// 12.5 t/hr, feedwater 104 degC. The operator commands open at the same
    /// design condition -- feedwater station in AUTO on the published 440 degC
    /// steam temperature, condenser at its design 7 kPa -- which is exactly
    /// [`crate::physics::PlantCommands::default`]; `app::tests::the_gui_defaults_are_the_plant_command_defaults`
    /// pins that. They are **initial display values, not
    /// a claim about this model's converged state**, and the derived
    /// quantities (duties, powers, residence times) start at zero because
    /// nothing has been computed yet.
    fn default() -> Self {
        Self {
            // Rods start near the critical position implied by the published
            // bank worth and cold clean excess (~0.60 inserted; see
            // `crate::physics::control_rods`), so the simulator opens close to
            // steady state rather than on a prompt excursion.
            control_rod_insertion_fraction: crate::physics::GUI_INITIAL_ROD_INSERTION,
            // The blower runs at startup; the operator trips it deliberately.
            circulator_tripped: false,
            water_ingress_triggered: false,
            dlofc_triggered: false,
            dlofc_scram_triggered: false,
            dlofc_discharged_kg: f64::NAN,
            dlofc_elapsed_s: f64::NAN,
            dlofc_vented_fraction: f64::NAN,
            dlofc_graphite_oxidised_kg: f64::NAN,
            dlofc_air_exchanged_fraction: f64::NAN,
            ingress_pressure_mpa: f64::NAN,
            primary_pressure_mpa: f64::NAN,
            primary_helium_kg: f64::NAN,
            break_flow_kg_s: f64::NAN,
            ingress_steam_kg: f64::NAN,
            ingress_graphite_corroded_kg: f64::NAN,
            ingress_h2_percent: f64::NAN,
            ingress_co_percent: f64::NAN,
            ingress_vented_fraction: f64::NAN,
            ingress_hydrolysis_out_of_range: false,
            // ~~"Feedwater in AUTO at the published 440 degC ... the opening
            // state is exactly `physics::PlantCommands::default()`."~~
            // **CORRECTED 2026-09-22.** Two claims here were false. The
            // feedwater station defaults to **MANUAL**, not AUTO (maintainer
            // change 2026-08-17, see `FeedwaterCommand::default`), and the
            // opening state was **not** `PlantCommands::default()` at all --
            // this block restated two operating-point numbers that had since
            // drifted from the constants the physics derives them from, and
            // `the_gui_defaults_are_the_plant_command_defaults` had been
            // failing because of it. See that test for the measured mismatch.
            //
            // Both are now DERIVED rather than restated, which is the actual
            // fix: a second copy of an operating point is what drifted, so
            // removing the copy is what stops it drifting again.
            feedwater_manual: true,
            feedwater_manual_flow_kg_per_s: default_feedwater_manual_flow_kg_per_s(),
            feedwater_target_steam_temp_k: 713.15,
            condenser_pressure_setpoint_kpa: 7.0,
            rps_enabled: false,
            trip_reset_requested: false,
            trip_reason: None,
            scram_insertion_fraction: 0.0,
            external_reactivity_dollars: 0.0,
            // Derived, not restated: `GUI_INITIAL_HELIUM_FLOW_FRACTION` is a
            // dimensionless FRACTION of rated (renamed from `..._KG_PER_S`
            // 2026-10-01), so the opening flow is 0.30 * 4.3 = 1.29 kg/s
            // (rated 4.3 kg/s from 2026-09-27 to 2026-10-01).
            // This field held a bare 4.3 until 2026-09-22, which opened the
            // GUI at RATED flow while the physics defaulted to part load --
            // and `GUI_INITIAL_ROD_INSERTION` was bisected at part load, so
            // the two were a matched pair that had come apart.
            helium_flow_setpoint_kg_per_s: (crate::physics::GUI_INITIAL_HELIUM_FLOW_FRACTION
                * crate::physics::nominal_helium_flow())
            .get::<uom::si::mass_rate::kilogram_per_second>(),
            reactor_power_mw: 10.0,
            prompt_power_mw: 10.0,
            delayed_power_mw: 0.0,
            fuel_temperature_k: 1069.0,
            bed_temperature_k: 700.0,
            // NAN until the first physics tick resolves a pebble -- the
            // opening frame must not show a fabricated fuel temperature.
            peak_kernel_temperature_k: f64::NAN,
            core_is_rz_tier: false,
            physics_published: false,
            peak_kernel_max_k: f64::NAN,
            peak_kernel_max_time_s: f64::NAN,
            peak_fuel_reset_requested: false,
            coefficient_set: crate::physics::coefficient_set::CoefficientSet::Cited,
            kernel_offset_k: f64::NAN,
            kernel_doppler_dollars: 0.0,
            release_circulating_ci_per_ci: 0.0,
            release_evaluated_at_kernel_k: f64::NAN,
            release: [NuclideReleaseSnapshot::default(); TRACKED_RELEASE_NUCLIDES],
            pebble_surface_k: f64::NAN,
            pebble_zone_boundary_k: f64::NAN,
            pebble_centre_k: f64::NAN,
            particle_sic_k: f64::NAN,
            receptors: [ReceptorSnapshot::default(); DISPERSION_RECEPTORS],
            tede: crate::physics::tede_accumulator::TedeSnapshot::default(),
            dispersion_grid: Vec::new(),
            control_volumes: Default::default(),
            dispersion_grid_weighting: Default::default(),
            dispersion_grid_cells: 0,
            dispersion_grid_half_width_m: 0.0,
            dispersion_grid_time_s: f64::NAN,
            map_field_cells_requested: crate::physics::atmospheric_dispersion::DEFAULT_GRID_CELLS,
            // The Map tab opens on the dose-rate basis (maintainer,
            // 2026-10-01), so the field is summed in its weighting from the
            // first frame; `FieldWeighting::default()` (ChiOverQ) stays the
            // channel's own default.
            map_field_weighting:
                crate::physics::atmospheric_dispersion::FieldWeighting::DoseRateUsvPerH,
            plume_clock_offset_s: 0.0,
            // The map regime's representative speed (inter-monsoon, 1 m/s;
            // `map_puff_model`, maintainer 2026-09-29).
            wind_speed_m_per_s: crate::physics::map_puff_model::default_speed_m_per_s(),
            wind_from_deg: 0.0,
            stability_class: "",
            dispersion_evaluated_at_s: f64::NAN,
            dispersion_source_rate_per_ci_bq_per_s: f64::NAN,
            dispersion_source_rate_absolute_bq_per_s: f64::NAN,
            dispersion_source_rate_absolute_by_nuclide_bq_per_s: [f64::NAN;
                TRACKED_RELEASE_NUCLIDES],
            reactivity_margin_dollars: 0.0,
            budget_external_dollars: 0.0,
            budget_fuel_dollars: 0.0,
            budget_moderator_dollars: 0.0,
            budget_xenon_dollars: 0.0,
            budget_net_dollars: 0.0,
            kinetics_beta: 7.26e-3,
            delayed_neutron_fraction_pcm: 650.0,
            core_inlet_temp_k: 442.15,
            core_outlet_temp_k: 600.15,
            hot_duct_temp_k: 600.15,
            helium_mass_flow_kg_per_s: 4.3,
            helium_tracer_flow_kg_per_s: 4.3,
            ihx_duty_mw: 0.0,
            sg_secondary_duty_mw: 0.0,
            ihx_outlet_temp_k: 439.15,
            helium_residence_time_s: 0.0,
            hot_duct_residence_time_s: 0.0,
            cold_duct_residence_time_s: 0.0,
            rpv_annuli_residence_time_s: 0.0,
            riser_residence_time_s: 0.0,
            sg_shell_residence_time_s: 0.0,
            sg_tube_residence_time_s: 0.0,
            primary_pressure_drop_kpa: 0.0,
            bed_pressure_drop_kpa: 0.0,
            circulator_power_mw: 0.0,
            passive_heat_loss_mw: 0.0,
            heat_to_rccs_mw: 0.0,
            centre_fuel_k: f64::NAN,
            bed_upflow_kg_per_s: f64::NAN,
            riser_heat_mw: 0.0,
            reflector_temp_k: f64::NAN,
            rpv_temp_k: f64::NAN,
            energy_source_j: 0.0,
            energy_stored_j: 0.0,
            energy_to_steam_generator_j: 0.0,
            energy_to_rccs_j: 0.0,
            energy_circulator_work_j: 0.0,
            energy_residual_j: 0.0,
            energy_other_boundary_j: 0.0,
            helium_cp_j_per_kg_k: 5193.0,
            steam_pressure_mpa: 4.0,
            sg_steam_outlet_temp_k: 509.15,
            // Superheated steam at 4.0 MPa, 440 degC (IAPWS-IF97 region 2).
            steam_enthalpy_j_per_kg: 3.307e6,
            turbine_inlet_temp_k: 713.15,
            turbine_power_mw: 0.0,
            steam_quality_after_turbine: 0.0,
            condenser_pressure_kpa: 7.0,
            // 12.5 t/hr of main steam.
            secondary_mass_flow_kg_per_s: 3.47,
            secondary_residence_time_s: 0.0,
            main_steam_line_residence_time_s: 0.0,
            exhaust_duct_residence_time_s: 0.0,
            feedwater_line_residence_time_s: 0.0,
            secondary_piping_inventory_kg: 0.0,
            // Saturated liquid at 104 degC, the published feedwater state.
            feedwater_enthalpy_j_per_kg: 4.36e5,
            condensate_enthalpy_j_per_kg: 1.63e5,
            feed_pump_power_mw: 0.0,
            net_cycle_power_mw: 0.0,
            condenser_duty_mw: 0.0,
            cooling_water_outlet_temp_k: 298.15,
            // The shaft is the one output field that is a genuine STATE rather
            // than a derived quantity, so it opens at its real initial
            // condition -- synchronous speed, matching
            // `TurbineGeneratorShaft::new`. Everything derived from it starts
            // at zero like the other derived fields.
            shaft_speed_rad_per_s: std::f64::consts::TAU * 50.0,
            shaft_speed_rpm: 3000.0,
            generator_electrical_power_mw: 0.0,
            generator_rating_mw: 0.0,
            steam_temperature_error_k: 0.0,
            feedwater_controller_output: 0.0,
            decay_heat_mw: 0.0,
            core_thermal_power_mw: 10.0,
            sim_time_s: 0.0,
            real_time_ratio: None,
            real_time_deficit_s: 0.0,
            behind_real_time: false,
            tick_compute_s: f64::NAN,
            tick_simulated_s: 0.0,
            fast_forward_enabled: false,
        }
    }
}

/// Bounded time-history buffers for the plot panel. Each entry is an
/// `[t_seconds, value]` pair suitable for `egui_plot`.
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize, serde::Deserialize))]
#[derive(Clone, Debug, Default)]
pub struct HtgrPlotData {
    /// Total reactor power \[MW\] vs time \[s\].
    pub reactor_power_mw: Vec<[f64; 2]>,
    /// Prompt-layer power \[MW\] vs time \[s\].
    pub prompt_power_mw: Vec<[f64; 2]>,
    /// Delayed-layer power \[MW\] vs time \[s\].
    pub delayed_power_mw: Vec<[f64; 2]>,
    /// Fuel temperature \[K\] vs time \[s\] -- the kinetics reactivity-feedback
    /// node ([`HtgrSnapshot::fuel_temperature_k`]), not the bed average. See
    /// that field's doc comment: it can run well below
    /// [`Self::bed_temperature_k`] after a trip, since it has no decay-heat
    /// source. Kept for diagnosing the kinetics/reactivity-feedback path, not
    /// for comparing against a helium temperature -- use
    /// [`Self::bed_temperature_k`] for that.
    pub fuel_temperature_k: Vec<[f64; 2]>,
    /// Bed-average pebble (graphite) temperature \[K\] vs time \[s\] -- the
    /// quantity the helium temperatures must never exceed. See
    /// [`HtgrSnapshot::bed_temperature_k`].
    pub bed_temperature_k: Vec<[f64; 2]>,
    /// Core outlet helium temperature \[K\] vs time \[s\].
    pub core_outlet_temp_k: Vec<[f64; 2]>,
    /// Turbine power \[MW\] vs time \[s\].
    pub turbine_power_mw: Vec<[f64; 2]>,
    /// Live peak fuel-kernel temperature \[K\] vs time \[s\]
    /// ([`HtgrSnapshot::peak_kernel_temperature_k`]; `NAN` while not
    /// resolved). The Plant page's bottom-right graph.
    pub peak_kernel_temperature_k: Vec<[f64; 2]>,
}

impl HtgrPlotData {
    /// Append one sample from `snapshot`, trimming each buffer to
    /// [`MAX_PLOT_SAMPLES`].
    pub fn push_sample(&mut self, snapshot: &HtgrSnapshot) {
        let t = snapshot.sim_time_s;
        push_capped(&mut self.reactor_power_mw, [t, snapshot.reactor_power_mw]);
        push_capped(&mut self.prompt_power_mw, [t, snapshot.prompt_power_mw]);
        push_capped(&mut self.delayed_power_mw, [t, snapshot.delayed_power_mw]);
        push_capped(
            &mut self.fuel_temperature_k,
            [t, snapshot.fuel_temperature_k],
        );
        push_capped(&mut self.bed_temperature_k, [t, snapshot.bed_temperature_k]);
        push_capped(
            &mut self.core_outlet_temp_k,
            [t, snapshot.core_outlet_temp_k],
        );
        push_capped(&mut self.turbine_power_mw, [t, snapshot.turbine_power_mw]);
        push_capped(
            &mut self.peak_kernel_temperature_k,
            [t, snapshot.peak_kernel_temperature_k],
        );
    }

    /// Row-shaped view of every buffer, one row per sample index -- feeds
    /// [`outram_park_digital_twin_engine::app_scaffold::CsvSnapshotPanel`]
    /// via [`crate::app::panels::draw_plots_csv_panel`], which is what
    /// actually builds CSV text from this (only on an "Update CSV Data"
    /// click, not every frame -- see that type's doc comment). Column order
    /// matches [`Self::CSV_HEADER`].
    ///
    /// All eight buffers are pushed together, in lockstep, by
    /// [`Self::push_sample`], so they share one length and one time value per
    /// index -- this reads `time_s` from `reactor_power_mw`'s own `[t, _]`
    /// pairs rather than assuming a separate time vector exists. Indexing
    /// directly (not defensively) is deliberate: if that lockstep invariant
    /// were ever broken, a panic here is the honest outcome, not a silently
    /// misaligned CSV row.
    pub fn to_rows(&self) -> Vec<Vec<String>> {
        (0..self.reactor_power_mw.len())
            .map(|i| {
                vec![
                    self.reactor_power_mw[i][0].to_string(),
                    self.reactor_power_mw[i][1].to_string(),
                    self.prompt_power_mw[i][1].to_string(),
                    self.delayed_power_mw[i][1].to_string(),
                    self.fuel_temperature_k[i][1].to_string(),
                    self.bed_temperature_k[i][1].to_string(),
                    self.core_outlet_temp_k[i][1].to_string(),
                    self.turbine_power_mw[i][1].to_string(),
                    self.peak_kernel_temperature_k[i][1].to_string(),
                ]
            })
            .collect()
    }

    /// Column names for [`Self::to_rows`], in order.
    pub const CSV_HEADER: [&'static str; 9] = [
        "time_s",
        "reactor_power_mw",
        "prompt_power_mw",
        "delayed_power_mw",
        "fuel_temperature_k",
        "bed_temperature_k",
        "core_outlet_temp_k",
        "turbine_power_mw",
        "peak_kernel_temperature_k",
    ];
}

/// Push `sample` onto `buf`, dropping the oldest entry if the buffer is full.
fn push_capped(buf: &mut Vec<[f64; 2]>, sample: [f64; 2]) {
    if buf.len() >= MAX_PLOT_SAMPLES {
        buf.remove(0);
    }
    buf.push(sample);
}

#[cfg(test)]
mod tests {
    /// The trend row lines up with its header: each named column carries
    /// that field (2026-12-01). A harness check on the logging glue.
    #[test]
    fn the_trend_row_matches_its_columns() {
        let mut s = HtgrSnapshot::default();
        s.reactor_power_mw = 1.5;
        s.bed_temperature_k = 1234.0;
        s.peak_kernel_temperature_k = 1300.0;
        s.primary_pressure_mpa = 2.25;
        s.dlofc_discharged_kg = 42.0;
        let row = s.trend_row();
        let at = |name: &str| row[HtgrSnapshot::TREND_COLUMNS.iter().position(|c| *c == name).expect("column")];
        assert_eq!(at("fission_mw"), 1.5);
        assert_eq!(at("bed_k"), 1234.0);
        assert_eq!(at("peak_kernel_k"), 1300.0);
        assert_eq!(at("primary_pressure_mpa"), 2.25);
        assert_eq!(at("dlofc_discharged_kg"), 42.0);
    }

    use super::*;
    use petir::mathf::RealMath;

    fn sample_snapshot(sim_time_s: f64) -> HtgrSnapshot {
        HtgrSnapshot {
            sim_time_s,
            reactor_power_mw: 10.0,
            prompt_power_mw: 9.0,
            delayed_power_mw: 1.0,
            fuel_temperature_k: 950.0,
            bed_temperature_k: 900.0,
            core_outlet_temp_k: 973.15,
            turbine_power_mw: 3.1,
            ..HtgrSnapshot::default()
        }
    }

    /// Methodology: push three samples through [`HtgrPlotData::push_sample`],
    /// then round-trip [`HtgrPlotData::to_rows`] through
    /// [`outram_park_digital_twin_engine::app_scaffold::rows_to_csv_string`]
    /// and an independent [`csv::Reader`], checking the header and every
    /// field of every row -- not just that a string came out.
    ///
    /// Result (2026-08-18): header matches exactly; all three rows carry the
    /// right time and the right value in every column.
    #[test]
    fn to_rows_round_trips_every_pushed_sample() {
        let mut plots = HtgrPlotData::default();
        for t in [0.0, 0.1, 0.2] {
            plots.push_sample(&sample_snapshot(t));
        }
        let rows = plots.to_rows();
        let csv_text = outram_park_digital_twin_engine::app_scaffold::rows_to_csv_string(
            &HtgrPlotData::CSV_HEADER,
            &rows,
        );

        let mut reader = csv::ReaderBuilder::new().from_reader(csv_text.as_bytes());
        assert_eq!(
            reader.headers().unwrap().iter().collect::<Vec<_>>(),
            HtgrPlotData::CSV_HEADER.to_vec()
        );
        let records: Vec<csv::StringRecord> = reader.records().map(|r| r.unwrap()).collect();
        assert_eq!(records.len(), 3);
        for (i, expected_t) in [0.0, 0.1, 0.2].iter().enumerate() {
            assert_eq!(records[i][0].parse::<f64>().unwrap(), *expected_t);
            assert_eq!(records[i][1].parse::<f64>().unwrap(), 10.0);
            assert_eq!(records[i][2].parse::<f64>().unwrap(), 9.0);
            assert_eq!(records[i][3].parse::<f64>().unwrap(), 1.0);
            assert_eq!(records[i][4].parse::<f64>().unwrap(), 950.0);
            assert_eq!(records[i][5].parse::<f64>().unwrap(), 900.0);
            assert_eq!(records[i][6].parse::<f64>().unwrap(), 973.15);
            assert_eq!(records[i][7].parse::<f64>().unwrap(), 3.1);
        }
    }

    /// Methodology: fill the buffer to
    /// [`outram_park_digital_twin_engine::app_scaffold::MAX_CSV_ROWS`] (4000,
    /// matching [`MAX_PLOT_SAMPLES`]) with slowly-varying (not identical,
    /// not degenerate) values on every column, so `f64::to_string()`'s
    /// variable-length output is representative of a real run rather than a
    /// constant that happens to print short. Build the CSV and measure its
    /// actual byte length -- the number the maintainer asked for when
    /// raising [`outram_park_digital_twin_engine::app_scaffold::MAX_CSV_ROWS`]
    /// from 1000 to 4000, 2026-08-18.
    ///
    /// # Results (measured 2026-08-18)
    ///
    /// **551,276 bytes -- 0.551 MB (decimal) / 0.526 MiB (binary)** for 4000
    /// rows x 8 columns of this simulator's actual field set, via `cargo
    /// test ... to_rows_at_max_csv_rows_measures_a_realistic_byte_size --
    /// --nocapture`. Roughly 138 bytes/row, 17 bytes/field -- consistent
    /// with `f64::to_string()`'s typical output width for values in the
    /// tens-to-thousands range with a handful of significant decimal
    /// digits, plus separators. The assertion is a loose sanity ceiling
    /// (2 MB), not a tight pin on this exact figure, since the byte count
    /// depends on `f64::to_string()`'s shortest-round-tripping-
    /// representation output, which is not deterministic-by-contract across
    /// floating-point library versions -- only the order of magnitude is.
    #[test]
    fn to_rows_at_max_csv_rows_measures_a_realistic_byte_size() {
        use outram_park_digital_twin_engine::app_scaffold::{rows_to_csv_string, MAX_CSV_ROWS};

        let mut plots = HtgrPlotData::default();
        for i in 0..MAX_CSV_ROWS {
            let t = i as f64 * 0.1;
            plots.push_sample(&HtgrSnapshot {
                sim_time_s: t,
                reactor_power_mw: 10.0 + (t * 0.001351).r_sin() * 2.0,
                prompt_power_mw: 9.0 + (t * 0.002213).r_sin() * 1.5,
                delayed_power_mw: 1.0 + (t * 0.000871).r_sin() * 0.3,
                fuel_temperature_k: 950.0 + (t * 0.000513).r_sin() * 40.0,
                bed_temperature_k: 900.0 + (t * 0.000377).r_sin() * 30.0,
                core_outlet_temp_k: 973.15 + (t * 0.000291).r_sin() * 15.0,
                turbine_power_mw: 3.1 + (t * 0.000662).r_sin() * 0.5,
                ..HtgrSnapshot::default()
            });
        }

        let rows = plots.to_rows();
        assert_eq!(rows.len(), MAX_CSV_ROWS);
        let csv_text = rows_to_csv_string(&HtgrPlotData::CSV_HEADER, &rows);
        let bytes = csv_text.len();
        println!(
            "4000-row HtgrPlotData CSV: {bytes} bytes ({:.4} MB, decimal; {:.4} MiB, binary)",
            bytes as f64 / 1_000_000.0,
            bytes as f64 / (1024.0 * 1024.0)
        );
        assert!(
            bytes < 2_000_000,
            "4000-row CSV grew to {bytes} bytes -- unexpectedly large, check for a runaway column"
        );
    }

    /// Methodology: an empty [`HtgrPlotData`] (opening frame, before any
    /// sample has been pushed) must produce zero rows, not panic on an
    /// empty buffer.
    ///
    /// Result (2026-08-18): passes.
    #[test]
    fn to_rows_on_an_empty_plot_data_is_empty() {
        let plots = HtgrPlotData::default();
        assert!(plots.to_rows().is_empty());
    }
}


