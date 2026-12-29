//! **From an assembly to the OpenMC-style types** (maintainer, 2026-12-24:
//! "have a superset"): anything described here can be run by
//! [`outrammc::Model`](crate::outrammc::Model) and its materials placed in an
//! `outrammc` geometry. Nothing here computes physics.

#[cfg(not(any(feature = "std", test)))]
#[allow(unused_imports)]
use crate::nostd_prelude::*;

use njoy_outram_park_fork::leapr::decks::SabMaterial;

use super::material::to_atoms_per_barn_cm;
use super::model::AssembledModel;
use super::resolve::ResolvedMaterial;
use crate::material::nuclide::Nuclide;
use crate::physics::keff::KeffSettings;

impl AssembledModel {
    /// This assembly as an [`outrammc::Model`](crate::outrammc::Model), with
    /// every run method of one. `nuclides` are the ones the run will be given,
    /// in the order of [`AssembledModel::nuclides`] (as
    /// [`AssembledModel::load_nuclides`] returns them): the delta-tracked
    /// regions' majorants are built from them, as
    /// [`AssembledModel::keff_with`] builds them. The source starts in
    /// [`AssembledModel::source_box`].
    ///
    /// Not carried over: the presets, the stationarity watcher and the
    /// diagnostics of `keff`. `settings` are used as given. The geometry is
    /// the one assembled: an edit made to the public `geometry` field
    /// afterwards is not carried over.
    #[must_use]
    pub fn to_model(&self, nuclides: &[Nuclide], settings: &KeffSettings) -> crate::outrammc::Model {
        let settings = crate::outrammc::Settings::from_keff(settings, self.source_box);
        crate::outrammc::Model::new(self.source_geometry.clone(), settings)
            .with_transport_materials(&self.materials)
            .majorants(&self.majorants(nuclides))
    }
}

impl ResolvedMaterial {
    /// This material as an [`outrammc::Material`](crate::outrammc::Material)
    /// (its temperature goes on the cells), and the thermal scattering laws it needs as `(nuclide
    /// name, law)` pairs. **The pairs are not optional physics**:
    /// `outrammc::Model::load` is given names only, so the loader must bind
    /// each law to its nuclide.
    #[must_use]
    pub fn to_outrammc(
        &self,
    ) -> (crate::outrammc::Material, Vec<(String, SabMaterial)>) {
        let mut material = crate::outrammc::Material::new(&self.name);
        let mut laws = Vec::new();
        for &(isotope, density) in &self.nuclides {
            material = material.add_nuclide(&isotope.name(), to_atoms_per_barn_cm(density));
            if let Some(law) = self.moderator.and_then(|m| m.law_for(isotope)) {
                laws.push((isotope.name(), law));
            }
        }
        (material, laws)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::isotopes::{C12, H1, O16, U235};
    use crate::model::masses::{AtomicMasses, MassSource};
    use crate::model::material::{atoms_per_barn_cm, Material, Moderator};

    /// Masses for the four nuclides used; the densities do not depend on them.
    fn masses() -> AtomicMasses {
        AtomicMasses::new([(H1, 1.0), (C12, 12.0), (O16, 16.0), (U235, 235.0)], MassSource::Given("unit test".into()))
    }

    /// The nuclides, their densities and the thermal law all survive.
    #[test]
    fn a_resolved_material_keeps_its_nuclides_and_thermal_laws() {
        let water = Material::from_atom_densities([
            (H1, atoms_per_barn_cm(6.6e-2)),
            (O16, atoms_per_barn_cm(3.3e-2)),
        ])
        .bound_in(Moderator::LightWater);
        let resolved = match water.resolve(&masses()) {
            Ok(r) => r,
            Err(e) => panic!("atom densities need no data: {e}"),
        };
        let (material, laws) = resolved.to_outrammc();
        assert_eq!(laws, [("H1".to_string(), SabMaterial::HInH2O)]);
        let fuel = Material::from_atom_densities([(U235, atoms_per_barn_cm(0.04)), (C12, atoms_per_barn_cm(0.01))]);
        assert!(match fuel.resolve(&masses()) {
            Ok(r) => r.to_outrammc().1.is_empty(),
            Err(e) => panic!("atom densities need no data: {e}"),
        });
        let sphere = crate::outrammc::Sphere(crate::outrammc::cm(1.0)).vacuum();
        let built = crate::outrammc::Geometry::new(vec![crate::outrammc::Cell::new(&material, -&sphere)]).lower();
        assert_eq!(built.nuclide_names, ["H1", "O16"]);
        assert_eq!(built.materials[0].components[0].atom_density, 6.6e-2);
    }
}
