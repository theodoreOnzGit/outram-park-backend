// SPDX-License-Identifier: AGPL-3.0-only
//! Convert ACE tables to OpenMC HDF5 files with this crate (gh:#2234).
//!
//! ```bash
//! cargo run --release -p njoy-outram-park-fork --example ace_to_hdf5 -- \
//!     OUT_DIR [--thermal T.ace ...] NUCLIDE.ace ...
//! ```
//!
//! Writes `OUT_DIR/<file stem>.h5` for each table, neutron tables with
//! `write_nuclide_as_openmc` (the file OpenMC's `export_to_hdf5` writes, also
//! where `write_nuclide` would refuse it as unsafe to transport; gh:#2248),
//! those after `--thermal` with `write_thermal`. A
//! command-line driver, so no test reaches `main`; the conversions it calls
//! are tested in `tests/nuclide_h5_from_ace.rs`.

use njoy_outram_park_fork::acer::read;
use njoy_outram_park_fork::hdf5::from_ace::nuclide_from_ace;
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

fn main() {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(must(args.next().ok_or("give the output folder"), "usage"));
    let mut thermal = false;
    for arg in args {
        if arg == "--thermal" {
            thermal = true;
            continue;
        }
        let path = Path::new(&arg);
        let stem = must(path.file_stem().ok_or("no file name"), &arg).to_string_lossy().into_owned();
        let h5 = out.join(format!("{stem}.h5"));
        let table = must(read::read(path), &arg);
        if thermal {
            must(write_thermal(&h5, &must(thermal_from_ace(&table, None), &arg)), &arg);
        } else {
            must(write_nuclide_as_openmc(&h5, &must(nuclide_from_ace(&table), &arg)), &arg);
        }
        println!("{}", h5.display());
    }
}
