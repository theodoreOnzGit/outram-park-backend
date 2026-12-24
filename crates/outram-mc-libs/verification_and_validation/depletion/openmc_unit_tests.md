# OpenMC's `test_deplete_*` unit tests (v0.16.0, gh:#2201, #2208, #2209)

Status 2026-12-24. "Not ported" means the feature it tests is not in this
workspace, or it tests Python object plumbing with no counterpart here.

| Upstream file | Here |
|---|---|
| `activation` | ported, `openmc_deplete_activation.rs` (capture identical, atoms 1.8e-15) |
| `chain`, `cram`, `decay`, `external_source_rates`, `independent_operator`, `microxs`, `transfer_rates`, `integrator` | ported, `openmc_unit_deplete*.rs`, `depletion_integrator_orders.rs` |
| `fission_yields` | ported, `openmc_deplete_fission_yields.rs` (exact; on the numeric helpers, no tallies) |
| `nuclide` | 4 of 8 ported, `openmc_deplete_nuclide.rs`. Not ported: `to_xml_element`, `validate`, `fission_yield_distribution`, `deepcopy` (no such features). One difference: our reader refuses a wrong `reactions=` count, which upstream ignores |
| `operator` | not ported: chain loading is the chain tests; a fission Q override is the caller's `ChainNuclideData::fission_q` |
| `keff_search_control` | not ported: asserts arguments stored by `integrator.add_keff_search_control`; the behaviour is `openmc_deplete_with_keff_search_control.rs` |
| `atom_number`, `reaction` | not ported: index and slice plumbing of classes we do not have |
| `coupled_operator` | not ported: material differentiation by volume is not implemented |
| `restart`, `continue` | not ported: no results file, so no restart or continue run |
| `resultslist` | not ported: no results file; activity, decay heat and mass of a result are not implemented |
