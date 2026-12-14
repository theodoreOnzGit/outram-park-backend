# CIET Educational Simulator

<!-- vv-unverified-banner -->
> ⚠️ **Unverified until validated.** All code in this workspace is **unverified and untrusted** unless a specific verification & validation (V&V) case demonstrates otherwise. V&V cases are human-reviewed and are intended for journal / arXiv publication — that is the trust workflow. See the workspace `VERIFICATION_AND_VALIDATION.md` and `RESPONSIBLE_USE.md`. Not for nuclear facility operation, reactor control, safety-critical, or licensing decisions.



# Intro 
(TBD) 

# Min Requirements 

- Rust 1.81
- a fast enough CPU to run in real-time (i7-10875H was good)
- 8 GB RAM, which is kind of the minimum for laptops in 2024
- 1920 x 1080 screen resolution (otherwise the full main page won't show properly)

# Basic installs before you run cargo run 

before
```bash
cargo run --release --example ciet_educational_simulator
```

you need, on ubuntu, basic dependencies besides the GUI

```bash
sudo apt install gcc libssl-dev pkg-config
```

~~Also, you need OpenBLAS in both MacOS and Linux.~~ **CORRECTED 2026-12-14:**
not any more. TUAS dropped `ndarray-linalg` (and with it OpenBLAS / MKL) for a
pure-Rust LU solver; see "Dependencies that changed" below.

# Ground truth, and dependencies that changed since NURETH-21 (gh:#2087)

Maintainer, 2026-12-14: "CIET v1 will do, that i believe is the NURETH
version", with "minimal agentic interferrence" so that it stays ground truth.
`ciet_simulator_v1` is the pre-agentic simulator as released in v0.1
(`8a048d327`, 2026-06-19). The agentic copy is the digital-twin engine's
`ciet_educational_simulator_v2` (with the OPC-UA interface and `ciet_web`).

The simulator's own code has had only mechanical edits since (rustfmt, renamed
module paths, Android gating, the PETIR maths routing below). The
**dependencies underneath it changed**, and those changes can move its numbers:

- **`roots` and `peroxide` -> `petir::roots` and PETIR's integration and
  splines** (gh:#989 and gh:#991, maintainer-merged 2026-10-20). TUAS's
  parallel-branch flow solves now run GSL's Brent through PETIR, with the old absolute tolerances and iteration caps, so
  converged flows can differ from the original in the last digits. The
  maintainer accepted this on 2026-12-14 ("i'm okay with it changing to petir
  roots").
- **`ndarray-linalg` (OpenBLAS / Intel MKL) -> `SquareMatrix`**, the
  pure-Rust LU port of OpenFOAM's (gh:#2081; one copy, in
  `petir::linalg::square_matrix`, re-exported by `outram-foam-basic-lib` and
  TUAS). The maintainer accepted this "as the regression tests passed too".
- **`chem-eng-real-time-process-control-simulator` controllers**: same public
  API (`alpha_nightly::controllers`), but since 2026-08-11 the transfer
  functions behind them are O(1) recurrences rather than v0.1.1's history of
  step responses, and since 2026-12-14 they run on `petir::transfer_fn`
  (gh:#2082). `src/lib/legacy_vs_agentic.rs` in that crate holds the two to
  within `exp(-20)` normwise.
- **`uom` without `std`, and every transcendental through PETIR**
  (gh:#985): `.sin()` and the like became `.r_sin()`, routed to PETIR's
  platform-independent maths instead of the platform libm.
- **`ndarray`, `thiserror`, `approx` -> their `no_std` forks**, when TUAS
  became `no_std` + `alloc`. Same code, no numerical change intended.



# Todo List 

## dependency bugs on some Windows Subsystem for Linux (WSL)

I'm running into some conflicting dependency issues with 
egui on WSL (), but not on my Linux Mint and Arch Linux 
machine... not sure why. I think it's just 
my pc, some WSL versions don't have this 
problem It can run on native windows though, but WSL is problematic.


## Performance

- Potentially, one could solve mass balances and energy balances on 
two different timesteps. This could help with simulation stability and 
performance. However, this technique needs to be tested. I wonder if Modelica 
has this capability. Or has this research been done? Perhaps can show novelty?


## Engineering 


- DRACS loop flowrates currently can only be simulated one way because 
I used absolute flowrates. This is a simplification that made coding easier.
This should change to be able to simulate negative flowrates. 


## User Interface and User Experience (UI and UX)


- branch blocking should be on the main page. perhaps it makes it easier?
use a radio button rather than a toggle button


## Features


## Regression, Testing, Validation and Verification

- V&V yet to be done properly


### forced circulation 

- validation for natural circulation 
- frequency response testing using (De Wet's Bode Plots)
- frequency response testing using (Poresky's Bode and Time Domain Plots)

### Natural circulation and startup

Need to analyse Zweibaum's experimental data around the loop for best 
results.


# For the future 

Hope to show that TUAS is compatible with 3D libraries to make 3D simulators.
So this is a showpiece for 2D simulator systems


# credits 


- Heat exchanger, heater, cooler and pump artwork was by DWSIM (licensed under 
GPLv3)

DWSIM has been used successfully in literature and compared to commercial 
products: 

Tangsriwong, K., Lapchit, P., Kittijungjit, T., Klamrassamee, T., 
Sukjai, Y., & Laoonual, Y. (2020, March). Modeling of chemical processes using 
commercial and open-source software: A comparison between Aspen Plus and 
DWSIM. In IOP Conference Series: Earth and Environmental 
Science (Vol. 463, No. 1, p. 012057). IOP Publishing.
