# OpenMC's regression tests and ours, by function

Which of OpenMC v0.16.0's 181 regression tests (`upstream/openmc`, `617d35a`)
have an equivalent here (gh:#2201; maintainer, 2026-12-23: "scout out those in
OpenMC which have similar or same functionality").

**How this was made, and what it is not.** Tests were matched by name, by the
one-line description in our test files and, for lattices, by reading the decks.
A row says our evidence covers the same **function**; except in the first row it
does **not** say OpenMC's own deck or numbers are reproduced. Treat "compared"
as partial coverage. OpenMC's Python unit tests and C++ tests are not mapped.

**CORRECTED 2026-12-25 (gh:#2201).** The levels and counts below predate the
generated decks. 99 of the 181 tests now have their own deck run by
both codes and compared bit for bit (`tests/openmc_decks_generated.rs`,
`openmc_regression_decks`, and the depletion tests); where a row below says
"compared" or "ours only" for one of them, that is superseded. Without one:
`random_ray_*`, `cmfd_*`, `mgxs_library_*`, `mg_*`, and `atomic_relaxation`, `compton_doppler`, `cpp_driver`, `dagmc`, `electron_heating`, `enrichment`, `external_moab`, `model_xml`, `ncrystal`, `photon_production`, `photon_production_fission`, `photon_source`, `plot`, `plot_overlaps`, `plot_projections`, `plot_voxel`, `pulse_height`, `source_dlopen`, `source_parameterized_dlopen`, `unstructured_mesh`, `volume_calc`, `weightwindows_fw_cadis`, `weightwindows_fw_cadis_local`, `weightwindows_fw_cadis_mesh`, `weightwindows_pulse_height`.

| level | meaning | OpenMC tests |
|---|---|---|
| same deck | OpenMC's deck run by both codes, bit for bit | 2 |
| compared | the same function compared with OpenMC, on our own inputs | 72 |
| ours only | we test it, but not against OpenMC | 38 |
| none | no test | 9 |
| not ours | out of this crate's scope or not ported | 60 |

| function | level | OpenMC tests | ours |
|---|---|---|---|
| Nested and hex lattices | same deck | `lattice_multiple`, `lattice_hex_coincident` | `openmc_regression_decks` |
| Lattices, universes | compared | `lattice`, `lattice_hex`, `lattice_hex_x`, `lattice_distribmat`, `lattice_distribrho`, `lattice_corner_crossing`, `lattice_large_pitch`, `asymmetric_lattice`, `universe`, `infinite_cell` | `lattice_distance_vs_openmc_code_to_code`, `nested_lattice_depth3`, `hex_lattice_axial_frame`, `lattice_tile_boundary_random_walk_698`; the whole-deck runs are not done |
| TRISO | ours only | `triso` | `cubic_triso_array`, `model_pebble`, `csg_nested_lattice_matches_openmc` (our own TRISO-in-hex model, bit for bit) |
| Cell transforms, distributed cells | ours only | `translation`, `complex_cell`, `filter_cellinstance`, `filter_distribcell`, `filter_translations`, `distribmat` | `cell_translation`, `distribcell_end_to_end`, `implicit_region_1576` |
| Surfaces | compared | `quadric_surfaces`, `torus` | `surface_distance_vs_openmc_code_to_code`, `composite_surfaces_vs_openmc` |
| Boundary conditions | compared | `periodic`, `periodic_6fold`, `periodic_cyls`, `periodic_hex`, `reflective_plane`, `white_plane`, `void` | `bc_vs_openmc_ensembles`, `rotational_periodic_quarter_vs_full`, `white_boundary_vs_openmc` |
| Eigenvalue bookkeeping, seeds, entropy | compared | `eigenvalue_genperbatch`, `eigenvalue_no_inactive`, `seed`, `stride`, `confidence_intervals`, `entropy`, `uniform_fs` | `openmc_bank_parity_2150`, `openmc_seeding_vs_openmc_code_to_code`, `shannon_entropy_vs_openmc`, ICSBEP parity |
| Nuclear data and collision physics | compared | `atomic_relaxation`, `energy_grid`, `energy_laws`, `salphabeta`, `resonance_scattering`, `ptables_off`, `multipole`, `iso_in_lab`, `density`, `create_fission_neutrons`, `electron_heating`, `compton_doppler` | the `*_vs_openmc*` sampler tests, `dbrc_single_scatter_vs_openmc`, `urr_sampling_vs_openmc`, ICSBEP parity; `iso_in_lab` and the photon-side cases have none |
| Cell rotation | ~~none~~ same deck (2026-12-25) | `rotation`, `adj_cell_rotation`, `filter_rotations`, `lattice_rotated` | ~~rotated cells are not ported~~ `openmc_decks_generated` |
| Cutoffs and albedo | ~~none~~ same deck (2026-12-25) | `energy_cutoff`, `time_cutoff`, `albedo_box` | ~~not ported as settings~~ `openmc_decks_generated` |
| Sources | compared | `source`, `source_file`, `source_mcpl_file`, `fixed_source` | `source_distributions_vs_openmc_code_to_code`, `source_polar_azimuthal` |
| Compiled custom sources | not ours | `source_dlopen`, `source_parameterized_dlopen` | C++ plug-in loading |
| Surface source, state point, restart | ~~ours only~~ compared (2026-12-25) | `surface_source`, `surface_source_write`, `statepoint_restart`, `statepoint_sourcesep`, `sourcepoint_batch`, `sourcepoint_latest`, `sourcepoint_restart`, `particle_restart_eigval`, `particle_restart_fixed`, `particle_restart_fixed_shared_secondary` | `surface_source_two_stage`; restart from a state point compared in memory (README, 2026-12-25); HDF5 restart files are not compared |
| Tally filters and scores | compared | `tallies`, `tally_aggregation`, `tally_arithmetic`, `tally_assumesep`, `tally_nuclides`, `tally_slice_merge`, `filter_cellfrom`, `filter_energyfun`, `filter_musurface`, `filter_reaction`, `score_current`, `surface_tally`, `filter_mesh`, `filter_meshborn`, `diff_tally`, `ifp` | `tally_filters_vs_openmc`, `mesh_vs_openmc`, `mesh_surface_vs_openmc_1712`; most scores are checked against definitions only (#2201 part B) |
| Triggers | ours only | `trigger_batch_interval`, `trigger_no_batch_interval`, `trigger_no_status`, `trigger_statepoint_restart`, `trigger_tallies` | fingerprint pin on a k trigger |
| Weight windows, survival biasing | ours only | `weightwindows`, `weightwindows_fw_cadis`, `weightwindows_fw_cadis_local`, `weightwindows_fw_cadis_mesh`, `weightwindows_pulse_height`, `survival_biasing` | `variance_reduction_*`; FW-CADIS needs random ray |
| Depletion | compared | `deplete_decay_only`, `deplete_no_transport`, `deplete_with_keff_search_control`, `deplete_with_transfer_rates`, `deplete_with_transport`, `microxs` | `independent_operator_vs_openmc_run`, `external_rates_vs_openmc_run`, `pincell_depletion_vs_openmc` (within tolerance, not bit for bit) |
| Multigroup | ours only | `mg_basic`, `mg_basic_delayed`, `mg_convert`, `mg_fixed_source_ww_fission_shared_secondary`, `mg_legendre`, `mg_max_order`, `mg_survival_biasing`, `mg_tallies`, `mg_temperature`, `mg_temperature_multi` | `physics_mg` unit tests and one recorded OpenMC comparison |
| MGXS generation | not ours | `mgxs_library_ce_to_mg`, `mgxs_library_ce_to_mg_nuclides`, `mgxs_library_condense`, `mgxs_library_correction`, `mgxs_library_distribcell`, `mgxs_library_hdf5`, `mgxs_library_histogram`, `mgxs_library_mesh`, `mgxs_library_no_nuclides`, `mgxs_library_nuclides`, `mgxs_library_specific_nuclides` | `njoy-outram-park-fork` |
| Volume calculation | compared | `volume_calc` | `volume_calc_vs_analytic` |
| Plots | compared | `plot`, `plot_overlaps`, `plot_projections`, `plot_voxel` | `geometry_plot_openmc_parity`, pixel for pixel; voxel plots not ported |
| Tracks and collision tracks | compared | `track_output`, `trace`, `collision_track` | `track_capture`, `collision_track_output`, `openmc_tracks_bit_identity_linux` |
| Model files and output | not ours | `model_xml`, `output`, `cpp_driver`, `enrichment` | XML reading and Python/C++ drivers; the Rust API builds models |
| Unstructured mesh | none | `unstructured_mesh`, `external_moab` | `unstructured` scoring exists, not compared |
| Pulse height and photons | not ours | `pulse_height`, `photon_production`, `photon_production_fission`, `photon_source`, `particle_production_fission` | `punggol` |
| CMFD | not ours | `cmfd_feed`, `cmfd_feed_2g`, `cmfd_feed_expanding_window`, `cmfd_feed_ng`, `cmfd_feed_rectlin`, `cmfd_feed_ref_d`, `cmfd_feed_rolling_window`, `cmfd_nofeed`, `cmfd_restart` | not ported |
| Random ray | not ours | `random_ray_adjoint_fixed_source`, `random_ray_adjoint_k_eff`, `random_ray_adjoint_local`, `random_ray_auto_convert`, `random_ray_auto_convert_bootstrap`, `random_ray_auto_convert_kappa_fission`, `random_ray_auto_convert_source_energy`, `random_ray_auto_convert_temperature`, `random_ray_cell_density`, `random_ray_cell_temperature`, `random_ray_diagonal_stabilization`, `random_ray_entropy`, `random_ray_fixed_source_domain`, `random_ray_fixed_source_linear`, `random_ray_fixed_source_mesh`, `random_ray_fixed_source_normalization`, `random_ray_fixed_source_subcritical`, `random_ray_halton_samples`, `random_ray_k_eff`, `random_ray_k_eff_mesh`, `random_ray_linear`, `random_ray_low_density`, `random_ray_point_source_locator`, `random_ray_s2`, `random_ray_void`, `random_ray_volume_estimator`, `random_ray_volume_estimator_linear` | not wanted (maintainer) |
| DAGMC, NCrystal | not ours | `dagmc`, `ncrystal` | not ported |

## Nested lattices

No OpenMC regression test nests three levels the way our fingerprint model does
(a hex lattice of pebbles, each holding a rectangular lattice of TRISO
particles). The closest are `lattice_multiple` (rectangular in rectangular),
`asymmetric_lattice` (also two rectangular levels, not yet ported) and `triso`
(one rectangular lattice of particles). `lattice_hex_coincident` is the hex
deck with the hardest boundaries. The first and the last are ported; our own
model is run through both codes in
`stats_move_fingerprints::csg_nested_lattice_matches_openmc`.

## Cheapest to port next

**SUPERSEDED 2026-12-25 (gh:#2201):** all of these are ported; see the note at
the top.

~~`asymmetric_lattice`, `lattice_hex`, `lattice_hex_x`, `quadric_surfaces`, `triso`, `periodic`, `void`, `reflective_plane`: mostly plain decks. Not checked deck by deck. Cell rotation, albedo boundaries, lab-isotropic scattering and settable cutoffs need the feature first.~~
