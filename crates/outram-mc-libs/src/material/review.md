# Review record: crates/outram-mc-libs/src/material

```toml
[kovan]
id = "review-record-crates-outram-mc-libs-src-material"
kind = "note"
origin = "kovan"
created = "2026-10-11T15:00:45Z"
modified = "2026-10-11T15:00:45Z"
```

The review record of this folder's code, created empty by kovan's "Index fresh".
Reviews, needs-fix notes and annotations are added by kovan's review wizard.
This file is human-owned: kovan never overwrites it.

# Review: sample_chi (github:theodoreOnzGit)

```toml
[kovan]
id = "review-sample-chi-theodoreonzgit-825a79e4"
kind = "review"
origin = "human"
created = "2026-11-25T15:43:46+08:00"
modified = "2026-11-25T15:43:46+08:00"
target = "fn:825a79e443ac2864"

[review]
path = "crates/outram-mc-libs/src/material/nuclide.rs::sample_chi"
by = "github:theodoreOnzGit"
rung = 3
date = "2026-11-25"
signed_at = "2026-11-25T15:43:47+08:00"
commit = "e5ae2118df25a2b1bcd3c58749c5628581f46652"
hash = "sha256:e9acd9e0a6e7581f4ff503c6a57abce3fdda6b63357ed4a2bb2eead784fbd87a"
doc_hash = "sha256:cc0e49ab07658770bb77dbe62bacd5f3e59c094cee92645523d475f159add015"
cargo_lock = "sha256:4a48251d078c2265757f8e935e6bb409d9e9caff8c543ed902119772ad0d2989"

[review.callees]
"fn:1908577c54eb6c34" = "sha256:1520d2bbbc61c1fe91173e5f65748d02b583adc93a1d6d8ffedf4c48561efeb7"
"fn:1d08615bd6c7649b" = "sha256:553a54ef7f23daecc33a254cf02973bf86b081036da1fb5e6c6123740ee6149c"
"fn:2993b3e95ff59d54" = "sha256:a3a50b7d11b2453552b3d60be74994514f61c0c481d3f21729423312bb08f6a5"
"fn:681ddf6544e7b60b" = "sha256:17638ea97982299a8f568290be2092c01c5d16f34183e2d73318e4c404ae4734"
"fn:6d306a540b3af9b7" = "sha256:3cdc12a6d6e63e424ad0969bf444f1a2791056c91e5aa28e98b0dbbf38497fe8"
"fn:9c11bc57171820e7" = "sha256:6a37471f95707478ecf918e5acd67e4d276c8b982d5b658fe44a5867f83e7623"
"fn:c255c9d36f1c9e80" = "sha256:d81212fbd8c93d1a29b659251f0e036c27a75e8145a9dcf1f1a1dcc9a5b56470"
"fn:ddcbfd0af4d2a0a5" = "sha256:e5826c07d17b7e7e4f09779812ef1de7dea6fb143a8914ca9279e12b16222db6"
"fn:fd0b8b0efd90aff2" = "sha256:cd3395c2b11020fd0583b18bf15870dcbda6612b240251a430a944c54bfadb80"

[review.checklist]
coding_standards = "yes"
doc_matches_behaviour = "yes"
error_handling = "panics_justified: follow openmc port"
independence = "someone_else"
limits_and_guards = "guarded_panics_justified: follows openmc port"
maintainability = "yes"
numerical_hazards = "other: follow openmc port, it is faithful"
test_reach = "reached_and_checked"
unintended_function = "no"
vv_case_author = "agent_wrote_or_cowrote"
vv_evidence = "reference_code_to_code"

[review.authorship]
kind = "mixed"
sessions = [
    "https://claude.ai/code/session_012Jf5jeczK6fvKddBWDrLwE",
    "https://claude.ai/code/session_01RK4L9ruHdU2JHaWPW4ozsc",
]

[review.signature]
key = "k1"
alg = "ed25519"
value = "UVoD4SxTsF4uZLE/r/+i1I8tmf0EikZz+JjLtB/ZxGwOztjv4A0v2Hq107ZdCBDWwCwV5Lm5/F9rn+jdycR5Bw=="

[[relation]]
target = "concept:02-nuclear-safety/nuclear-design/neutron-transport/continuous-energy-collision-physics"
kind = "implements"
```

Consulted with ChatGPT to search openmc source, sample_chi seems to be a faithful port mirroring the intent of OpenMC here: https://github.com/openmc-dev/openmc/blob/develop/src/distribution_energy.cpp

## Sign-off

Reviewed by github:theodoreOnzGit at rung 3 on 2026-11-25, commit e5ae2118df.

# Review: Nuclide::native_energy_grid (github:theodoreOnzGit)

```toml
[kovan]
id = "review-native-energy-grid-theodoreonzgit-b11e6f88"
kind = "review"
origin = "human"
created = "2026-11-26T16:26:09+08:00"
modified = "2026-11-26T16:26:09+08:00"
target = "fn:b11e6f88048217e3"

[review]
path = "crates/outram-mc-libs/src/material/nuclide.rs::Nuclide::native_energy_grid"
by = "github:theodoreOnzGit"
rung = 3
date = "2026-11-26"
signed_at = "2026-11-26T16:26:09+08:00"
commit = "623e226215539233f65f60bc550aedd324cf03b8"
hash = "sha256:0c7cfc3b4680a0d523205db02511d73a4e0729b7e57be7da703aa81f564cc5e2"
doc_hash = "sha256:c275fdb3ffc4924b60a4f1da3425cc282c3161388d77ecd48c7c0edf4ae5a851"
cargo_lock = "sha256:f01119ef723c81b98b22a0bd1030fcc4965b939f2c757c626b5986870ad940ee"

[review.callees]
"fn:4362f749e01b0362" = "sha256:b04889fb6ba48f1da401be1e76b97899e434db63896f7f0db25eb510a83fec18"
"fn:f814efdc7ebb9162" = "sha256:f570d98c3dffa498e91a11b5a27d6d0519c34fa009740261c9f9ae81f3a38a3a"

[review.checklist]
coding_standards = "yes"
doc_matches_behaviour = "yes"
error_handling = "panics_justified: openmc wld also panic by default ofr most functions"
independence = "someone_else"
limits_and_guards = "guarded_panics_justified: openmc doesn't use results to return, but there are number guards for energies between max and min"
maintainability = "yes"
numerical_hazards = "other: openmc wld also panic by default ofr most functions"
test_reach = "reached_and_checked"
unintended_function = "no"
vv_case_author = "agent_wrote_or_cowrote"
vv_evidence = "reference_code_to_code"

[review.authorship]
kind = "agent"
sessions = ["https://claude.ai/code/session_019rKVr4tmtzxqs6WvW1NZS3"]

[review.signature]
key = "k1"
alg = "ed25519"
value = "pTarZAbLg+sEmap1e8gAGaiF7gQGOCnvC3+vqwFLIZTKkRZ2uCqSOHW3gGnP2Fal71/5cgmbjqCqDG1bF2bHAA=="

[[relation]]
target = "concept:02-nuclear-safety/nuclear-design/neutron-transport/continuous-energy-collision-physics"
kind = "implements"
```

native energy grid does a union grid (i only thoroughly reviewed the high fidelity pointwise XS arm)

for bounding majorants, we want to ensure that interpolated points do not go beyond their adjacent points in the bounding energy grids

I was worried that there may be some spurrious peak in between..

However, the peaks themselves are defined by fixed energy grid points, with linear interpolation between them

Given this linear interpolation assumption, and the fact that the union grid is used (a combination of all energy grids across all pointwise XS)

we will never have a spurrious peak between the energy grids 

This of course assumes that the pointwise XS is fine enough to capture all peaks

However, this assumption is already used for pendf or ACE type files which become OpenMC's hdf5 files and Serpent's datafiles, which end up coming from NJOY anyhow.

If those assumptions are accepted for those codes, i don't see why not for OutramMC

So i think this is a reasonable assumption.

## Sign-off

Reviewed by github:theodoreOnzGit at rung 3 on 2026-11-26, commit 623e226215.

# Review: Nuclide::native_energy_grid_with_thinning (github:theodoreOnzGit)

```toml
[kovan]
id = "review-native-energy-grid-with-thinning-theodoreonzgit-7c0bb0b0"
kind = "review"
origin = "human"
created = "2026-12-06T13:19:28+08:00"
modified = "2026-12-06T13:19:28+08:00"
target = "fn:7c0bb0b0e115299a"

[review]
path = "crates/outram-mc-libs/src/material/nuclide.rs::Nuclide::native_energy_grid_with_thinning"
by = "github:theodoreOnzGit"
rung = 3
date = "2026-12-06"
signed_at = "2026-12-06T13:19:31+08:00"
commit = "e4a0d394429a5e37085d0b09a170729b60250b61"
hash = "sha256:739addd1b4aa64b3b96e6c0f1208d55cdd632b665e786b6182ee74c8f1167a72"
doc_hash = "sha256:271538c60c3e2cc5cbb11b794c815630b24cdc2218036dbea2435fc523a12509"
cargo_lock = "sha256:7ccd2ec4e11460f5e199cba51376220e9327d7b9b02d9ec9c810bcb001ecaa3d"

[review.callees]
"fn:1efbfb85eea78b6f" = "sha256:90205f2df8b7b677562cd42f75ce35714b410fe6b1e060443bf3cd9a2cde478b"
"fn:4362f749e01b0362" = "sha256:b04889fb6ba48f1da401be1e76b97899e434db63896f7f0db25eb510a83fec18"
"fn:c66499131d932600" = "sha256:02377bf5fabcee98e3a5a5ac86499f791b55d361b93f907fc7794a107e0901d2"
"fn:fedfdbf7bfe57f84" = "sha256:085270c5e6ff8dd3656d0994629d583ace12e56d400f9c8595fdf9e153550ace"

[review.checklist]
coding_standards = "yes"
doc_matches_behaviour = "yes"
error_handling = "returns_result"
independence = "someone_else"
limits_and_guards = "guarded_returns_result"
maintainability = "yes"
numerical_hazards = "other: Can't tell from this function, only does dispatch"
test_reach = "reached_and_checked"
unintended_function = "no"
vv_case_author = "agent_wrote_or_cowrote"
vv_evidence = "reference_code_to_code"

[review.authorship]
kind = "agent"
sessions = [
    "https://claude.ai/code/session_019rKVr4tmtzxqs6WvW1NZS3",
    "https://claude.ai/code/session_01RK4L9ruHdU2JHaWPW4ozsc",
]

[review.signature]
key = "k1"
alg = "ed25519"
value = "ATYa8uOy4WEdj1kDEGbXTLwa+99Bu7gb+TfIvSMhGSU7pYRp+iAiy3XTCTyuFi10jC8v9BdiSE2bK1dxB8moCw=="

[[relation]]
target = "concept:02-nuclear-safety/nuclear-design/neutron-transport/delta-tracking/majorant"
kind = "implements"
```

this is a dispatcher file, depending on whether the source is pointwise or not, it will add all the vector of (energy, XS) into the nodes vector, then thin out the energy points based on the tolerance. 

User can specify Option::None, for no thinning.

It is 1e-12 for many parts, but this is up to the user when constructing the union grid (and thinning)

quite similar to RECONR reconstruction of Total XS from constituent XS

## Sign-off

Reviewed by github:theodoreOnzGit at rung 3 on 2026-12-06, commit e4a0d39442.

# Review: thin_energy_nodes (github:theodoreOnzGit)

```toml
[kovan]
id = "review-thin-energy-nodes-theodoreonzgit-1efbfb85"
kind = "review"
origin = "human"
created = "2026-12-06T13:25:43+08:00"
modified = "2026-12-06T21:43:28+08:00"
target = "fn:1efbfb85eea78b6f"

[review]
path = "crates/outram-mc-libs/src/material/nuclide.rs::thin_energy_nodes"
by = "github:theodoreOnzGit"
rung = 3
date = "2026-12-06"
signed_at = "2026-12-06T21:43:29+08:00"
commit = "55e810625c4941d5c7f3e2da65971187f8ed055d"
hash = "sha256:1dd36123982ada9fb35c2bb3141cf4eae387dcdc5ac57490addca2317e6395d4"
doc_hash = "sha256:5b195f36305780aeb2ed86fa5fa53c7c688a3479689f3938d9586b2fa02124bc"
cargo_lock = "sha256:7ccd2ec4e11460f5e199cba51376220e9327d7b9b02d9ec9c810bcb001ecaa3d"

[review.callees]
"fn:fedfdbf7bfe57f84" = "sha256:085270c5e6ff8dd3656d0994629d583ace12e56d400f9c8595fdf9e153550ace"

[review.checklist]
coding_standards = "yes"
doc_matches_behaviour = "yes"
error_handling = "returns_result"
independence = "someone_else"
limits_and_guards = "guarded_returns_result"
maintainability = "yes"
numerical_hazards = "none_found"
test_reach = "reached_and_checked"
unintended_function = "no"
vv_case_author = "agent_wrote_or_cowrote"
vv_evidence = "unit_tests_only"

[review.authorship]
kind = "human"

[review.signature]
key = "k1"
alg = "ed25519"
value = "reRBToH2auWkHpXwzDwV1oV4o6w3DKT8Bkuxt3RlyzGyBvNLBBFbfDl4AiqGbswYAbFGbDnSvHjdyJnw9DsQCw=="

[[relation]]
target = "concept:02-nuclear-safety/nuclear-design/neutron-transport/delta-tracking/majorant"
kind = "implements"
```

The thinning logic makes sense, one looks at a vector of energies (nodes)
thereafter, there are guards to retain or discard energy points depending on the supplied energy bounds.

The bounds themselves are included to ensure that the min and max energies themselves are included

Therafter, i see that the grid is sorted

the for loop does the actual thinning,
so that if the difference between the present energy and last energy is less than the tolerance,
we don't push the energy to the new union grid

otherwise, we push it to the new grid

the union grid si in the grid variable

## Sign-off

Reviewed by github:theodoreOnzGit at rung 3 on 2026-12-06, commit 55e810625c.
