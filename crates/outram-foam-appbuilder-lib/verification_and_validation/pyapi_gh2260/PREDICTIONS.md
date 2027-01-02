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
