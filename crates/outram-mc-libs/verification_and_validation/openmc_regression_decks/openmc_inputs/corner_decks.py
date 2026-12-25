"""Decks for rays aimed at the edges and corners of an all-reflective cube:
the starts and directions of `corner_grazing_history_terminates_without_pingpong`
(`tests/openmc_notebooks/triso.rs`), one fixed-source deck per ray.

Usage: python corner_decks.py <empty output directory>
"""
import pathlib
import sys

import openmc

STARTS = [(0.5 - 1e-11, 0.5 - 1e-11, 0.0), (0.5 - 1e-9, 0.5 - 1e-9, 0.0),
          (0.5 - 1e-9, 0.5 - 1e-9, 0.5 - 1e-9), (0.5 - 1e-7, 0.5 - 1e-7, 0.0),
          (-0.5 + 1e-9, -0.5 + 1e-9, 0.0)]
DIRECTIONS = [(1.0, 1.0, 0.0), (1.0, 1.0, 1.0), (1.0, 1.0e-6, 0.0), (1.0e-6, 1.0, 0.0),
              (1.0, 1.0e-3, 0.0), (-1.0, -1.0, 0.3)]


def main(out):
    n = 0
    for start in STARTS:
        for direction in DIRECTIONS:
            openmc.reset_auto_ids()
            water = openmc.Material()
            water.add_nuclide("H1", 2.0)
            water.add_nuclide("O16", 1.0)
            water.set_density("g/cm3", 0.5)
            box = openmc.model.RectangularParallelepiped(
                -0.5, 0.5, -0.5, 0.5, -0.5, 0.5, boundary_type="reflective")
            model = openmc.Model()
            model.geometry = openmc.Geometry([openmc.Cell(fill=water, region=-box)])
            model.settings.run_mode = "fixed source"
            model.settings.particles = 50
            model.settings.batches = 2
            # OpenMC loses rays that hit an edge exactly; let the run finish.
            model.settings.max_lost_particles = 1000
            model.settings.source = openmc.IndependentSource(
                space=openmc.stats.Point(start),
                angle=openmc.stats.Monodirectional(direction),
                energy=openmc.stats.Discrete([1.0e6], [1.0]))
            tally = openmc.Tally(tally_id=1)
            tally.scores = ["flux", "total"]
            model.tallies = [tally]
            folder = pathlib.Path(out) / f"corner_{n:02}"
            folder.mkdir()
            model.export_to_model_xml(folder / "model.xml")
            n += 1


if __name__ == "__main__":
    main(sys.argv[1])
