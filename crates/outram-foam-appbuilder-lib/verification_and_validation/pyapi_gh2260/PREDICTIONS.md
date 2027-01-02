# Predictions: the `pyapi` setup API against ESI v2506 (gh:#2260)

Written 2027-01-02, **before** any upstream or port run on an exported case.
Research, education and V&V only.

| id | prediction | reasoning |
|---|---|---|
| P1 | Upstream `blockMesh` + `pimpleFoam` run the exported cavity unchanged. | The files restate the gh:#1363 cavity case. |
| P2 | Upstream's `U`, `p`, `phi` on the exported case are bit-identical to the gh:#1363 `cavity_esi` reference at all 7 snapshots. | Same numbers, schemes and controls; only file formatting differs (`0.1` against `0.1`, shortest round-trip form). |
| P3 | The file route (`from_case`, `run`) is bit-identical to upstream at all 7 snapshots. | The ESI step is bit-identical on this case already; the mesh now comes from the port's `blockMesh`, whose points were bit-identical to upstream for straight-edged blocks (gh:#1458). |
| P4 | The direct route is bit-identical to the file route. | Both call the same mesh, field and solver functions, so a difference would mean export or import lost something. |
| P5 | Risk to P3: the mesh geometry. The port's mesh reader derives face and cell geometry from points and faces, and gh:#1473 records that one of the workspace's centre/area routines differs from upstream's at round-off. The cavity's uniform orthogonal cells should not expose it. | |

## GeN-Foam case (written 2027-01-02, before GeN-Foam or the port ran it)

Guided slab 1 stated through the API: 151 cells, one group, six precursor
families, `diffusionNeutronics`, eigenvalue, to `endTime` 60.

Two changes were made to the port first, both from reading upstream, neither
yet measured: the pseudo-time driver now solves with the port of OpenFOAM's
PCG/DIC, and adds `Sp(sigmaRemoval)` to the diagonal before the boundary
coefficients.

| id | prediction | reasoning |
|---|---|---|
| G1 | GeN-Foam `652b3da` runs the exported case after `blockMesh -region neutroRegion`, 230 steps. | It is the guided tutorial with the fields restated. |
| G2 | `keff`, `power` and the first residual are bit-identical at every step, and the final `flux0` in every cell. | Same matrix, same solver, same operation order. |
| G3 | If G2 misses, the first difference is at step 1 and is round-off sized, from the mesh geometry or the order of the explicit sources. | |
