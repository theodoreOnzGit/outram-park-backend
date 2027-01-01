// SPDX-License-Identifier: AGPL-3.0-only
//! Rewrite one ACE table (Type 1 or Type 2) as Type 1 text.
//!
//! ```text
//! cargo run --release --example ace_to_type1 -- IN.ace OUT.ace
//! ```
//!
//! For the library sweep (gh:#2248): NJOY2016 can write ENDF/B-VIII.0 B-10
//! only as Type 2 (its Type-1 formatter stops in `change`), and OpenMC does
//! not read NJOY's Type 2.

use njoy_outram_park_fork::acer::read::read;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 2 {
        eprintln!("usage: ace_to_type1 IN.ace OUT.ace");
        std::process::exit(2);
    }
    match read(&args[0]) {
        Ok(table) => match std::fs::write(&args[1], table.to_type1_string()) {
            Ok(()) => println!("{}", args[1]),
            Err(e) => {
                eprintln!("{}: {e}", args[1]);
                std::process::exit(1);
            }
        },
        Err(e) => {
            eprintln!("{}: {e}", args[0]);
            std::process::exit(1);
        }
    }
}
