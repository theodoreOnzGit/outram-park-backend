//! Write every nuclide of the embedded CORE windowed-multipole library as an
//! OpenMC WMP HDF5 file `<name>.h5`, so OpenMC can run on the same data.
//!
//! `cargo run --release -p njoy-outram-park-fork --example wmp_core_to_h5 -- <dir>`

use njoy_outram_park_fork::wmp::WmpLibrary;

fn main() {
    // An example's `main`: CLI glue, not reached by a test (`write_h5` is).
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: wmp_core_to_h5 <dir>");
        std::process::exit(2);
    };
    let library = WmpLibrary::core();
    for name in library.names() {
        let written = match library.get(name) {
            // A record with no resonance poles (H2) has nothing to write.
            Ok(wmp) if wmp.poles.is_empty() => continue,
            Ok(wmp) => wmp.write_h5(std::path::Path::new(&dir).join(format!("{name}.h5"))),
            Err(e) => Err(e),
        };
        match written {
            Ok(()) => println!("{name}"),
            Err(e) => {
                eprintln!("{name}: {e}");
                std::process::exit(1);
            }
        }
    }
}
