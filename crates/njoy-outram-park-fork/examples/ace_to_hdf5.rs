// SPDX-License-Identifier: AGPL-3.0-only
//! Convert ACE tables to OpenMC HDF5 files with this crate (gh:#2234).
//!
//! ```bash
//! cargo run --release -p njoy-outram-park-fork --example ace_to_hdf5 -- \
//!     OUT_DIR [--njoy ENDF PENDF HEATR HEATR_LOCAL] NUCLIDE.ace ...
//! cargo run --release -p njoy-outram-park-fork --example ace_to_hdf5 -- \
//!     OUT_DIR [--divide-incoherent-elastic] --thermal [--endf TSL] T.ace ...
//! ```
//!
//! Writes `OUT_DIR/<file stem>.h5` for each table, neutron tables with
//! `write_nuclide_as_openmc` (the file OpenMC's `export_to_hdf5` writes, also
//! where `write_nuclide` would refuse it as unsafe to transport; gh:#2248),
//! those after `--thermal` with `write_thermal`.
//!
//! `--njoy` gives the next neutron table the tapes of the NJOY run that made
//! it, so the file holds what `IncidentNeutron.from_njoy` adds (gh:#2253);
//! `--endf` gives the next thermal table its evaluation, as
//! `ThermalScattering.from_njoy(use_endf_data=True)` does (gh:#2254). A
//! command-line driver, so no test reaches `main`; the conversions it calls
//! are tested in `tests/nuclide_h5_from_ace.rs` and
//! `tests/hdf5_from_njoy.rs`.

use njoy_outram_park_fork::acer::read;
use njoy_outram_park_fork::endf::tape::Tape;
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
use njoy_outram_park_fork::hdf5::from_njoy::{IncidentNeutron, NjoyTapes};
use njoy_outram_park_fork::hdf5::nuclide_write::write_nuclide_as_openmc;
use njoy_outram_park_fork::hdf5::thermal_from_ace::{thermal_from_ace, write_thermal};
use std::path::{Path, PathBuf};

fn must<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(e) => {
            eprintln!("ace_to_hdf5: {what}: {e}");
            std::process::exit(1)
        }
    }
}

fn tape(arg: Option<String>) -> Tape {
    let path = must(arg.ok_or("missing tape path"), "usage");
    let bytes = must(std::fs::read(&path), &path);
    must(Tape::from_bytes(&bytes), &path)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(must(args.next().ok_or("give the output folder"), "usage"));
    let mut thermal = false;
    let (mut njoy, mut endf, mut divide) = (None, None, false);
    while let Some(arg) = args.next() {
        if arg == "--njoy" {
            let (endf, pendf) = (tape(args.next()), tape(args.next()));
            let (heatr, heatr_local) = (tape(args.next()), tape(args.next()));
            njoy = Some(NjoyTapes { endf, pendf, heatr, heatr_local });
            continue;
        }
        if arg == "--endf" {
            endf = Some(tape(args.next()));
            continue;
        }
        if arg == "--divide-incoherent-elastic" {
            divide = true;
            continue;
        }
        if arg == "--thermal" {
            thermal = true;
            continue;
        }
        let path = Path::new(&arg);
        let stem = must(path.file_stem().ok_or("no file name"), &arg).to_string_lossy().into_owned();
        let h5 = out.join(format!("{stem}.h5"));
        let table = must(read::read(path), &arg);
        if thermal {
            let mut data = must(thermal_from_ace(&table, None), &arg);
            if let Some(tsl) = endf.take() {
                must(data.use_endf_data(&tsl, divide), &arg);
            }
            must(write_thermal(&h5, &data), &arg);
        } else if let Some(tapes) = njoy.take() {
            must(must(IncidentNeutron::from_njoy(&table, &tapes), &arg).export_to_hdf5(&h5), &arg);
        } else {
            must(write_nuclide_as_openmc(&h5, &must(nuclide_from_ace(&table), &arg)), &arg);
        }
        println!("{}", h5.display());
    }
}
