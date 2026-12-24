// Reference values for tests/surface_tracking_vs_openmc.rs (gh:#2205, #2213):
// OpenMC's own Surface::normal / reflect / diffuse_reflect and
// Region::distance, called from libopenmc.so. Every number is printed as hex
// bits. Prints to stdout; see run.sh.
#include "openmc/cell.h"
#include "openmc/position.h"
#include "openmc/random_lcg.h"
#include "openmc/surface.h"
#include <cinttypes>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <memory>
#include <pugixml.hpp>
#include <string>
#include <vector>

using openmc::Direction;
using openmc::Position;

static uint64_t bits(double x) { uint64_t b; std::memcpy(&b, &x, 8); return b; }
static void out(double x) { std::printf(" %016" PRIx64, bits(x)); }
static void out(Position p) { out(p.x); out(p.y); out(p.z); }

// Input choice only; every input is printed.
static uint64_t state = 0x9e3779b97f4a7c15ULL;
static double uni(double a, double b)
{
  state = state * 6364136223846793005ULL + 1442695040888963407ULL;
  return a + (b - a) * static_cast<double>(state >> 11) * 0x1p-53;
}
static Position point() { return {uni(-3, 3), uni(-3, 3), uni(-3, 3)}; }
static Direction direction()
{
  Position u {uni(-1, 1), uni(-1, 1), uni(-1, 1)};
  return u / u.norm();
}

struct Spec { const char* type; std::vector<double> c; };

int main()
{
  const std::vector<Spec> specs = {
    {"x-plane", {1.0}},                                   // 1
    {"y-plane", {-0.7}},                                  // 2
    {"z-plane", {0.3}},                                   // 3
    {"plane", {0.3, -0.5, 0.8, 0.9}},                     // 4
    {"x-cylinder", {0.1, -0.2, 1.7}},                     // 5
    {"y-cylinder", {0.4, 0.3, 1.3}},                      // 6
    {"z-cylinder", {-0.2, 0.5, 2.1}},                     // 7
    {"sphere", {0.1, 0.2, -0.3, 2.0}},                    // 8
    {"x-cone", {0.2, -0.1, 0.3, 0.6}},                    // 9
    {"y-cone", {-0.3, 0.2, 0.1, 1.4}},                    // 10
    {"z-cone", {0.1, 0.1, -0.4, 0.9}},                    // 11
    {"quadric", {1.0, 0.7, 1.3, 0.1, -0.2, 0.15, 0.3, -0.4, 0.2, -2.5}}, // 12
    {"x-torus", {0.1, 0.0, -0.1, 2.0, 0.5, 0.4}},         // 13
    {"y-torus", {0.0, 0.2, 0.1, 1.8, 0.4, 0.6}},          // 14
    {"z-torus", {-0.1, 0.1, 0.0, 2.2, 0.6, 0.5}},         // 15
  };
  pugi::xml_document doc;
  for (size_t i = 0; i < specs.size(); ++i) {
    auto node = doc.append_child("surface");
    node.append_attribute("id") = static_cast<int>(i + 1);
    node.append_attribute("type") = specs[i].type;
    std::string coeffs;
    char buf[40];
    for (double c : specs[i].c) {
      std::snprintf(buf, sizeof buf, "%.17g ", c);
      coeffs += buf;
    }
    node.append_attribute("coeffs") = coeffs.c_str();
    std::string t = specs[i].type;
    std::unique_ptr<openmc::Surface> s;
    if (t == "x-plane") s = std::make_unique<openmc::SurfaceXPlane>(node);
    else if (t == "y-plane") s = std::make_unique<openmc::SurfaceYPlane>(node);
    else if (t == "z-plane") s = std::make_unique<openmc::SurfaceZPlane>(node);
    else if (t == "plane") s = std::make_unique<openmc::SurfacePlane>(node);
    else if (t == "x-cylinder") s = std::make_unique<openmc::SurfaceXCylinder>(node);
    else if (t == "y-cylinder") s = std::make_unique<openmc::SurfaceYCylinder>(node);
    else if (t == "z-cylinder") s = std::make_unique<openmc::SurfaceZCylinder>(node);
    else if (t == "sphere") s = std::make_unique<openmc::SurfaceSphere>(node);
    else if (t == "x-cone") s = std::make_unique<openmc::SurfaceXCone>(node);
    else if (t == "y-cone") s = std::make_unique<openmc::SurfaceYCone>(node);
    else if (t == "z-cone") s = std::make_unique<openmc::SurfaceZCone>(node);
    else if (t == "quadric") s = std::make_unique<openmc::SurfaceQuadric>(node);
    else if (t == "x-torus") s = std::make_unique<openmc::SurfaceXTorus>(node);
    else if (t == "y-torus") s = std::make_unique<openmc::SurfaceYTorus>(node);
    else s = std::make_unique<openmc::SurfaceZTorus>(node);
    openmc::model::surfaces.push_back(std::move(s));
    openmc::model::surface_map[static_cast<int>(i + 1)] = static_cast<int>(i);
    std::printf("S %zu %s", i, specs[i].type);
    for (double c : specs[i].c) out(c);
    std::printf("\n");
  }

  // Normal, specular and diffuse (white) reflection.
  for (size_t i = 0; i < openmc::model::surfaces.size(); ++i) {
    const auto& s = *openmc::model::surfaces[i];
    for (int k = 0; k < 200; ++k) {
      Position r = point();
      Direction u = direction();
      uint64_t seed = 1 + i * 100000 + k;
      std::printf("N %zu", i);
      out(r); out(u); out(s.normal(r)); out(s.reflect(r, u, nullptr));
      std::printf(" %" PRIu64, seed);
      out(s.diffuse_reflect(r, u, &seed));
      std::printf(" %" PRIu64 "\n", seed);
    }
  }

  // Region::distance, then a second flight from the crossing point, once
  // straight on and once specularly reflected.
  const char* regions[] = {
    "-8",                 // simple
    "-8 1 -7",            // simple intersection
    "-1 | -8",            // union
    "-8 (1 | -6)",        // mixed
    "~(-8 7)",            // complement
    "(-13 | -5) 3",       // torus in a union
    "-12 | (-11 -8)",     // quadric and cone
  };
  for (int g = 0; g < 7; ++g) {
    openmc::Region region(regions[g], g);
    for (int k = 0; k < 600; ++k) {
      Position r = point();
      Direction u = direction();
      auto [d, i] = region.distance(r, u, 0);
      std::printf("R %d", g);
      out(r); out(u);
      std::printf(" 0");
      out(d);
      std::printf(" %d\n", i);
      if (i == 0 || !(d < 1e300)) continue;
      Position r2 = r + d * u;
      auto [d2, i2] = region.distance(r2, u, i);
      std::printf("R %d", g);
      out(r2); out(u);
      std::printf(" %d", i);
      out(d2);
      std::printf(" %d\n", i2);
      Direction v =
        openmc::model::surfaces[std::abs(i) - 1]->reflect(r2, u, nullptr);
      v /= v.norm();
      auto [d3, i3] = region.distance(r2, v, -i);
      std::printf("R %d", g);
      out(r2); out(v);
      std::printf(" %d", -i);
      out(d3);
      std::printf(" %d\n", i3);
    }
  }
}
