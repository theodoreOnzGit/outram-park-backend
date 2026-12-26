// SPDX-License-Identifier: AGPL-3.0-only

//! **`openmc.data.DataLibrary`, and loading a model's data from it**
//! (gh:#2234).
//!
//! [`DataLibrary`] reads OpenMC's `cross_sections.xml`;
//! [`Model::load_data`] loads every nuclide and S(a,b) table the model names,
//! steered by [`Settings::ptables`], [`Settings::temperature`] and
//! [`Settings::resonance_scattering`], as `openmc.run` does.
//!
//! Temperatures follow upstream's `temperature_method = "nearest"`
//! (`src/nuclide.cpp`, `src/thermal.cpp`): a nuclide reads the library
//! temperature nearest each cell that holds it (a cell without one takes its
//! material's), and one further than `tolerance` away is an error.
//!
//! Differences from OpenMC:
//! - `"interpolation"` and `temperature_range` are not ported;
//! - windowed multipole data come from the set built into
//!   `njoy-outram-park-fork`, not the library's `wmp` entries;
//! - one S(a,b) table is read at one temperature, so materials sharing a table
//!   whose temperatures pick different ones are refused.

use std::path::{Path, PathBuf};

use njoy_outram_park_fork::hdf5::cross_sections_xml::{CrossSectionsIndex, LibraryType};
use njoy_outram_park_fork::hdf5::nuclide_read::{read_nuclide_header, read_nuclide_selected};
use njoy_outram_park_fork::hdf5::thermal_read::{read_thermal_header, read_thermal_selected};
use njoy_outram_park_fork::wmp::WmpLibrary;

use crate::geometry::cell::CellFill;
use crate::material::nuclide::Nuclide;
use crate::physics::scatter::ResonanceScatteringMethod;
use crate::material::thermal::ThermalScattering;
use crate::pyapi::Model;

/// `openmc.Settings.temperature` (the `"nearest"` method only).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemperatureSettings {
    /// `temperature['default']` \[K\].
    pub default_kelvin: f64,
    /// `temperature['tolerance']` \[K\].
    pub tolerance_kelvin: f64,
    /// `temperature['multipole']`.
    pub multipole: bool,
}

impl Default for TemperatureSettings {
    fn default() -> Self {
        TemperatureSettings { default_kelvin: 293.6, tolerance_kelvin: 10.0, multipole: false }
    }
}

/// `openmc.Settings.resonance_scattering`, present when `enable` is true.
#[derive(Debug, Clone, PartialEq)]
pub struct ResonanceScattering {
    /// `'method'`.
    pub method: ResonanceScatteringMethod,
    /// `'energy_min'` \[eV\].
    pub energy_min_ev: f64,
    /// `'energy_max'` \[eV\].
    pub energy_max_ev: f64,
    /// `'nuclides'`; empty for every nuclide with 0 K data.
    pub nuclides: Vec<String>,
}

impl Default for ResonanceScattering {
    fn default() -> Self {
        ResonanceScattering {
            method: ResonanceScatteringMethod::Rvs,
            energy_min_ev: 0.01,
            energy_max_ev: 1000.0,
            nuclides: Vec::new(),
        }
    }
}

/// Why a model's data could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataError(pub String);

impl core::fmt::Display for DataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DataError {}

/// `openmc.data.DataLibrary`.
#[derive(Debug, Clone)]
pub struct DataLibrary {
    index: CrossSectionsIndex,
}

impl DataLibrary {
    /// `DataLibrary.from_xml(path)`: a `cross_sections.xml`.
    ///
    /// # Errors
    ///
    /// An unreadable or malformed file.
    pub fn from_xml<P: AsRef<Path>>(path: P) -> Result<Self, DataError> {
        match CrossSectionsIndex::read_file(path.as_ref()) {
            Ok(index) => Ok(DataLibrary { index }),
            Err(e) => Err(DataError(e.to_string())),
        }
    }

    fn path(&self, name: &str, kind: LibraryType) -> Result<PathBuf, DataError> {
        // The same name appears as both a neutron and a `wmp` entry in some
        // libraries, so match the kind too.
        let found = self
            .index
            .of_kind(kind)
            .into_iter()
            .find(|entry| entry.materials.iter().any(|m| m == name));
        match found {
            Some(entry) => Ok(match &self.index.directory {
                Some(dir) => dir.join(&entry.path),
                None => entry.path.clone(),
            }),
            None => Err(DataError(format!("cross_sections.xml has no {kind:?} data for {name}"))),
        }
    }
}

/// The labels of `available` nearest each of `wanted`, lowest temperature
/// first and without repeats.
fn nearest(
    name: &str,
    available: &[(String, f64)],
    wanted: &[f64],
    tolerance: f64,
) -> Result<Vec<(String, f64)>, DataError> {
    let mut chosen: Vec<(String, f64)> = Vec::new();
    for &t in wanted {
        let best = available
            .iter()
            .min_by(|a, b| (a.1 - t).abs().total_cmp(&(b.1 - t).abs()));
        match best {
            Some(found) if (found.1 - t).abs() < tolerance => {
                if !chosen.iter().any(|c| c.0 == found.0) {
                    chosen.push(found.clone());
                }
            }
            _ => {
                let have: Vec<&str> = available.iter().map(|a| a.0.as_str()).collect();
                return Err(DataError(format!(
                    "no data for {name} at or near {t} K; available: {have:?}"
                )));
            }
        }
    }
    chosen.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok(chosen)
}

impl Model {
    /// The temperatures of the material cells whose material satisfies `holds`.
    fn temperatures_where(&self, holds: impl Fn(usize) -> bool) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        for cell in &self.geometry.cells {
            let CellFill::Material(m) = cell.fill else { continue };
            if !holds(m) {
                continue;
            }
            let t = cell.temperature.unwrap_or(self.materials[m].temperature_kelvin);
            if !out.iter().any(|&o| o == t) {
                out.push(t);
            }
        }
        out
    }

    fn load_nuclide(&self, library: &DataLibrary, name: &str) -> Result<Nuclide, DataError> {
        let path = library.path(name, LibraryType::Neutron)?;
        let fail = |e: njoy_outram_park_fork::NjoyError| DataError(format!("{name}: {e}"));
        let header = read_nuclide_header(&path).map_err(fail)?;
        let resonance = self.settings.resonance_scattering.as_ref().filter(|r| {
            if r.nuclides.is_empty() {
                header.has_zero_kelvin
            } else {
                r.nuclides.iter().any(|n| n == name)
            }
        });
        let Some(index) = self.nuclide_names.iter().position(|n| n == name) else {
            return Err(DataError(format!("{name} is not a nuclide of this model")));
        };
        let mut wanted = self.temperatures_where(|m| {
            self.materials[m].components.iter().any(|c| c.nuclide_idx == index)
        });
        let temperature = self.settings.temperature;
        if wanted.is_empty() {
            wanted.push(temperature.default_kelvin);
        }
        let chosen = nearest(name, &header.temperatures, &wanted, temperature.tolerance_kelvin)?;
        let primary = chosen
            .iter()
            .position(|c| (c.1 - temperature.default_kelvin).abs() < temperature.tolerance_kelvin)
            .unwrap_or(0);
        let read = |label: &str, resonant: bool| -> Result<Nuclide, DataError> {
            let extra: &[&str] = if resonant { &["0K"] } else { &[] };
            let data = read_nuclide_selected(&path, Some(label), extra).map_err(fail)?;
            let built = Nuclide::from_hdf5(&data, name).map_err(fail)?;
            let Some(r) = resonance.filter(|_| resonant) else { return Ok(built) };
            let built = built.with_dbrc(r.energy_max_ev);
            if !built.has_dbrc() {
                return Err(DataError(format!("{name} has no 0 K elastic data")));
            }
            Ok(built
                .with_resonance_scattering_method(r.method)
                .with_resonance_scattering_energy_min(r.energy_min_ev))
        };
        let mut others = Vec::new();
        for (i, c) in chosen.iter().enumerate() {
            if i != primary {
                others.push(read(&c.0, resonance.is_some())?);
            }
        }
        let built = read(&chosen[primary].0, resonance.is_some())?.with_temperature_data(others);
        let built = if self.settings.ptables { built } else { built.without_urr_probability_tables() };
        Ok(match WmpLibrary::core().get(name) {
            Ok(wmp) if temperature.multipole && !wmp.poles.is_empty() => {
                built.with_multipole_unchecked(wmp)
            }
            _ => built,
        })
    }

    fn load_table(
        &self,
        library: &DataLibrary,
        table: &str,
    ) -> Result<(ThermalScattering, Vec<String>), DataError> {
        let path = library.path(table, LibraryType::ThermalScattering)?;
        let fail = |e: njoy_outram_park_fork::NjoyError| DataError(format!("{table}: {e}"));
        let header = read_thermal_header(&path).map_err(fail)?;
        let users: Vec<usize> = self
            .s_alpha_beta
            .iter()
            .filter(|s| s.1 == table)
            .map(|s| s.0)
            .collect();
        let mut wanted = self.temperatures_where(|m| users.contains(&m));
        let temperature = self.settings.temperature;
        if wanted.is_empty() {
            wanted.push(temperature.default_kelvin);
        }
        let chosen = nearest(table, &header.temperatures, &wanted, temperature.tolerance_kelvin)?;
        let [(label, _)] = chosen.as_slice() else {
            return Err(DataError(format!(
                "{table}: the model needs more than one temperature of this table"
            )));
        };
        let data = read_thermal_selected(&path, Some(&header.table), Some(label)).map_err(fail)?;
        Ok((ThermalScattering::from_hdf5_thermal(data), header.nuclides))
    }

    /// Load every nuclide and S(a,b) table the model names from `library`, as
    /// `openmc.run` does. Run the model with the returned nuclides, and call
    /// this once ([`Model::load_with_thermal`]).
    ///
    /// # Errors
    ///
    /// A name or temperature the library does not have, or an unreadable file.
    pub fn load_data(&mut self, library: &DataLibrary) -> Result<Vec<Nuclide>, DataError> {
        let mut nuclides = Vec::with_capacity(self.nuclide_names.len());
        for name in &self.nuclide_names {
            nuclides.push(self.load_nuclide(library, name)?);
        }
        let mut tables: Vec<(String, (ThermalScattering, Vec<String>))> = Vec::new();
        for (_, table, _) in &self.s_alpha_beta {
            if !tables.iter().any(|t| &t.0 == table) {
                tables.push((table.clone(), self.load_table(library, table)?));
            }
        }
        // `load_with_thermal` asks for the nuclides in `nuclide_names` order.
        let mut loaded = nuclides.into_iter();
        let out = self.load_with_thermal::<DataError>(
            |name| loaded.next().ok_or_else(|| DataError(format!("{name} was not loaded"))),
            |table| {
                match tables.iter().find(|t| t.0 == table) {
                    Some(t) => Ok(t.1.clone()),
                    None => Err(DataError(format!("{table} was not loaded"))),
                }
            },
        );
        out.map_err(DataError)
    }
}
