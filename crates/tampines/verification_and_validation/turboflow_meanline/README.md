# Mean-line axial turbine (TurboFlow port): V&V record (gh:#2043)

> **Research, education and V&V only.** AI-written port and record, not
> reviewed by a human. Plan and gates, fixed before the port:
> [`PLAN.md`](PLAN.md). Reference harness: `crates/tampines/dev/turboflow_reference/`.

Code: `crates/tampines/src/turbomachinery/meanline_axial/`. Reference:
TurboFlow `cd4b28b`, run unmodified (Python 3.11.18, numpy 1.26.4, scipy
1.17.1, CoolProp 6.8.0).

Reproduce: `cargo test --release -p tampines --lib -- turbomachinery --nocapture`.

## G2: geometry (gh:#2045), 2026-12-03

**Methodology.** For the three Kofskey configurations, every key of
`calculate_full_geometry` (areas, mean, hub, tip and shroud radii at inlet,
throat and outlet, heights, flaring and gauging angles, and the ratios),
cascade by cascade, plus `number_of_stages`. Relative difference; gate 1e-12.
Test: `geometry::tests::full_geometry_matches_turboflow`.

**Result. PASS.** 330 values compared. The worst relative difference is
**2.6e-16**, one ulp (Kofskey 1974 rotor gauging angle, -55.607625027062460
against -55.607625027062475). The cause is `acos` from glibc libm (numpy)
against musl `libm` (PETIR). Every other value is bit-identical.

**What it adds to the turbine (gh:#166).** Areas follow each row's own
annulus. On the two-stage machine the annulus area grows from 21 468 mm² at
the first stator inlet to 32 678 mm² at the last rotor outlet.

**Pictures, for review** (drawn from the assembled `TurbineGeometry`, not
from the inputs): `meridional_kofskey1972_1stage.png`,
`meridional_kofskey1972_2stage.png` and `meridional_kofskey1974.png`, with
their SVGs.
- **What each shows:** each row's hub and tip lines, the shroud line where
  there is tip clearance (dashed), and the throat station with its mean
  radius.
- **Checked by eye:**
  - stators and rotors alternate;
  - the annulus opens toward the exhaust;
  - rotor clearances of 0.30 mm and 0.38 mm sit above the blade tip;
  - the throat sits at 5/6 of each row's axial chord.
- **Not checked:** the axial gaps between rows. They are a drawing choice (the
  geometry carries no axial spacing), stated on the image.
