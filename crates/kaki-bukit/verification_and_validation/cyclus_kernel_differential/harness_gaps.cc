// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//
// Second kernel-differential harness ("gaps"): calls libcyclus built at the
// pinned commit (cyclus d4faab7) for the routines harness.cc did not cover —
// the remaining pyne::nucname converters, Position::ToString, toolkit::Squash,
// toolkit::CommodityRecipeContext, and tracked-material decay (never / manual
// / lazy). Every routine exercised is cyclus's own, unmodified; no kernel is
// re-typed here. Output: output/gaps.txt, replayed by
// tests/cyclus_kernel_differential_gaps*.rs.
//
// Format as harness.cc: one record per line, first word a tag; doubles as
// the 16 hex digits of their bit pattern; strings as "X" + hex of their
// bytes (so empty strings and spaces survive); exceptions as E1
// (pyne::NotANuclide), E2 (pyne::IndeterminateNuclideForm), E3 (any other
// std::exception), E4 (anything else).
//
// The tracked-material section needs the private Material::comp_ to print a
// composition without triggering lazy decay (comp() decays in "lazy" mode).
// The access specifiers are therefore defined away for the cyclus headers
// only, after every standard header is included. This changes no layout and
// no code in libcyclus; it only lets this test read a member.
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <exception>
#include <limits>
#include <map>
#include <random>
#include <set>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>
#include <boost/shared_ptr.hpp>
#include <boost/pointer_cast.hpp>

#define private public
#define protected public
#include "comp_math.h"
#include "composition.h"
#include "context.h"
#include "env.h"
#include "error.h"
#include "facility.h"
#include "material.h"
#include "product.h"
#include "pyne.h"
#include "recorder.h"
#include "timer.h"
#include "toolkit/commodity_recipe_context.h"
#include "toolkit/position.h"
#include "toolkit/res_manip.h"
#undef private
#undef protected

using cyclus::CompMap;
using cyclus::Composition;
using cyclus::Material;
using cyclus::Product;
namespace nn = pyne::nucname;

static const uint64_t kSeed = 20261202;
static std::mt19937_64 rng(kSeed);

static std::string H(double v) {
  uint64_t b;
  std::memcpy(&b, &v, 8);
  char s[20];
  std::snprintf(s, sizeof s, "%016llx", static_cast<unsigned long long>(b));
  return s;
}
static std::string X(const std::string& s) {
  std::string o = "X";
  char b[4];
  for (unsigned char c : s) {
    std::snprintf(b, sizeof b, "%02x", c);
    o += b;
  }
  return o;
}
static double U01() { return static_cast<double>(rng() >> 11) * 0x1.0p-53; }
static int RI(int n) { return static_cast<int>(rng() % static_cast<uint64_t>(n)); }
static double LogU(double lo, double hi) { return std::pow(10.0, lo + (hi - lo) * U01()); }
static std::string M(const CompMap& m) {
  std::string s = std::to_string(m.size());
  for (auto& kv : m) s += " " + std::to_string(kv.first) + " " + H(kv.second);
  return s;
}

// Runs f and prints its outcome as a token.
template <typename F>
static std::string Try(F f) {
  try {
    return f();
  } catch (pyne::nucname::NotANuclide&) {
    return "E1";
  } catch (pyne::nucname::IndeterminateNuclideForm&) {
    return "E2";
  } catch (std::exception&) {
    return "E3";
  } catch (...) {
    return "E4";
  }
}
static std::string I(int v) { return std::to_string(v); }

// ---------------------------------------------------------------- nucname
static void NucInt(int n) {
  std::string o = "NUCI " + I(n);
  o += " " + Try([&] { return I(nn::id(n)); });
  o += " " + Try([&] { return I(nn::zzaaam(n)); });
  o += " " + Try([&] { return I(nn::zzzaaa(n)); });
  o += " " + Try([&] { return X(nn::zzllaaam(n)); });
  o += " " + Try([&] { return I(nn::mcnp(n)); });
  o += " " + Try([&] { return X(nn::serpent(n)); });
  o += " " + Try([&] { return X(nn::nist(n)); });
  o += " " + Try([&] { return I(nn::cinder(n)); });
  o += " " + Try([&] { return X(nn::fluka(n)); });
  o += " " + Try([&] { return X(nn::alara(n)); });
  o += " " + Try([&] { return I(nn::sza(n)); });
  o += " " + Try([&] { return I(nn::groundstate(n)); });
  o += " " + Try([&] { return X(nn::name(n)); });
  o += " " + Try([&] { return I(nn::isnuclide(n) ? 1 : 0); });
  o += " " + Try([&] { return I(nn::iselement(n) ? 1 : 0); });
  o += " " + Try([&] { return I(nn::zzaaam_to_id(n)); });
  o += " " + Try([&] { return I(nn::zzzaaa_to_id(n)); });
  o += " " + Try([&] { return I(nn::mcnp_to_id(n)); });
  o += " " + Try([&] { return I(nn::cinder_to_id(n)); });
  o += " " + Try([&] { return I(nn::sza_to_id(n)); });
  o += " " + Try([&] { return I(nn::state_id_to_id(n)); });
  // id_to_state_id evaluates nuc_id + 10000; where that overflows (UB) the
  // compiled reference iterates the map from end() and never stops, so it
  // is not called there ("U").
  if (n > std::numeric_limits<int>::max() - 10000)
    o += " U";
  else
    o += " " + Try([&] { return I(nn::id_to_state_id(n)); });
  o += " " + Try([&] { return I(nn::znum(n)); });
  o += " " + Try([&] { return I(nn::anum(n)); });
  o += " " + Try([&] { return I(nn::snum(n)); });
  std::printf("%s\n", o.c_str());
}

static void NucStr(const std::string& s) {
  std::string o = "NUCS " + X(s);
  o += " " + Try([&] { return I(nn::id(s)); });
  o += " " + Try([&] { return I(nn::isnuclide(s) ? 1 : 0); });
  o += " " + Try([&] { return I(nn::iselement(s) ? 1 : 0); });
  o += " " + Try([&] { return X(nn::name(s)); });
  o += " " + Try([&] { return I(nn::zzllaaam_to_id(s)); });
  o += " " + Try([&] { return I(nn::serpent_to_id(s)); });
  o += " " + Try([&] { return I(nn::nist_to_id(s)); });
  o += " " + Try([&] { return I(nn::alara_to_id(s)); });
  o += " " + Try([&] { return I(nn::fluka_to_id(s)); });
  o += " " + Try([&] { return I(nn::zzaaam_to_id(s)); });
  o += " " + Try([&] { return I(nn::zzzaaa_to_id(s)); });
  o += " " + Try([&] { return I(nn::mcnp_to_id(s)); });
  o += " " + Try([&] { return I(nn::cinder_to_id(s)); });
  o += " " + Try([&] { return I(nn::sza_to_id(s)); });
  std::printf("%s\n", o.c_str());
}

static std::string Lower(std::string s) {
  for (auto& c : s) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
  return s;
}

static void Nucname() {
  nn::_load_state_map();
  for (auto& kv : nn::state_id_map) std::printf("STMAP %d %d\n", kv.first, kv.second);
  std::vector<int> keys;
  for (auto& kv : nn::state_id_map) keys.push_back(kv.first);

  std::vector<int> ints = {0, 1, -1, 5, 92, 95, 118, 119, 999, 1000, 1001, 92235, 92635,
                           95242, 95642, 95942, 922350, 922351, 2350920, 2350921, 999999,
                           1000000, 1000001, 9999999, 10000000, 10000001, 10010000,
                           920000000, 922350000, 922350001, 952420000, 952420001, 1180000000,
                           1130000000, 2147483647, -2147483647 - 1, 400, 500, 399, 1399,
                           215149, 215300, 6291456, 30000000, 10040000, 94000000, 940000000};
  for (int k = 0; k < 600; ++k) {
    int z = 1 + RI(120);
    int a = RI(5) == 0 ? RI(1000) : z + RI(6 * z + 1);
    if (a > 999) a = 999;
    int s = RI(3) == 0 ? RI(13) : 0;
    ints.push_back(z * 10000000 + a * 10000 + s);
  }
  for (int k = 0; k < 300; ++k) {
    int z = 1 + RI(120), a = z + RI(3 * z + 1);
    if (a > 999) a = 999;
    ints.push_back(z * 10000 + a * 10 + RI(10));
  }
  for (int k = 0; k < 300; ++k) {
    int z = 1 + RI(120), a = RI(300);
    ints.push_back(RI(2) ? z * 1000 + a : z * 1000 + a + 300 + 100 * (1 + RI(5)));
  }
  for (int k = 0; k < 300; ++k) {
    int z = 1 + RI(120), a = z + RI(3 * z + 1);
    if (a > 999) a = 999;
    ints.push_back(a * 10000 + z * 10 + RI(10));
  }
  for (int k = 0; k < 300; ++k) {
    int z = 1 + RI(120), a = z + RI(3 * z + 1);
    if (a > 999) a = 999;
    ints.push_back(RI(6) * 1000000 + z * 1000 + a);
  }
  for (int k = 0; k <= 130; ++k) ints.push_back(k);
  for (int k = 0; k < 1000; ++k) {
    double m = LogU(0, 9.33);
    int v = static_cast<int>(m);
    ints.push_back(RI(10) == 0 ? -v : v);
  }
  for (int k = 0; k < 300; ++k) {
    int key = keys[RI(static_cast<int>(keys.size()))];
    int r = RI(4);
    if (r == 0) ints.push_back(key);
    else if (r == 1) ints.push_back((key / 10000) * 10000 + 1 + RI(4));
    else if (r == 2) ints.push_back(key + 1);
    else ints.push_back(key + 10000 * (RI(3) - 1));
  }
  for (int n : ints) NucInt(n);

  std::vector<std::string> strs = {"", "-", "--", "---", "AB", "U", "u", "UNAT", "U-nat",
                                   "Unat", "nat", "92-U-235", "92-U-235m", "2-He-4", "92-Pu-239",
                                   "95-Am-242m", "1-H-1", "U-235", "U235", "u235m", "235U",
                                   "235u", "242AM", "242Amm", "AM242M", "Am-242m", "am:242",
                                   "U:235", "u:nat", "92235", " 92235", "+92235", "-92235",
                                   "922350", "9X2", "1e5", "M", "235", "0", "00", "U-", "-U",
                                   "92-U", "92--U-235", "U-235-", "H1", "Nh285", "Og294",
                                   "Lv293", "Cn285", "Fl289", "136-XE", "239-PU", "LITHIUM",
                                   "BERYLLIU", "beryllium", "TRITIUM", "HYDROG-1", "99-TC",
                                   "241-AM", "XENON", "TIN", "U*", "U235*", "*", ":", "U:",
                                   "99999999999", "U99999999999", "Cs137137137137"};
  for (int k = 0; k < 900; ++k) {
    int z = 1 + RI(118);
    int a = z + RI(2 * z + 1);
    int s = RI(4) == 0 ? 1 : 0;
    int id = z * 10000000 + a * 10000 + s;
    std::string sym;
    try {
      sym = nn::name(z * 10000000);
    } catch (...) {
      continue;
    }
    std::string as = std::to_string(a);
    std::string m = s ? "M" : "";
    switch (RI(9)) {
      case 0: strs.push_back(sym + as + m); break;
      case 1: strs.push_back(Lower(sym) + "-" + as + Lower(m)); break;
      case 2: strs.push_back(std::to_string(z) + "-" + sym + "-" + as + Lower(m)); break;
      case 3: strs.push_back(as + sym); break;
      case 4: strs.push_back(Lower(sym) + ":" + as); break;
      case 5: strs.push_back(sym + "-nat"); break;
      case 6: strs.push_back(std::to_string(nn::zzaaam(id))); break;
      case 7: strs.push_back(std::to_string(id)); break;
      default: strs.push_back(sym); break;
    }
  }
  for (auto& kv : nn::fluka_zz) {
    strs.push_back(kv.first);
    strs.push_back(Lower(kv.first));
  }
  const char cs[] = "AaBbCcHhMmNnTtUuXx0123456789-:*+ ";
  for (int k = 0; k < 900; ++k) {
    int len = RI(11);
    std::string s;
    for (int i = 0; i < len; ++i) s += cs[RI(static_cast<int>(sizeof cs - 1))];
    strs.push_back(s);
  }
  for (auto& s : strs) NucStr(s);
}

// --------------------------------------------------------------- position
static void Positions() {
  std::vector<std::pair<double, double>> in = {
      {0, 0}, {90, 180}, {-90, -180}, {51.5074, -0.1278}, {48.8566, 2.3522},
      {-1e-7, -1e-7}, {1e-5, 1e-5}, {-1e-5, -1e-5}, {0.5, 0.5}, {9.9999999, 99.9999999},
      {10, 100}, {-10, -100}, {9.99999, 99.99999}, {0.00025, 0.00025}, {1.0 / 3, 2.0 / 3},
      {45.12345678, 123.45678912}, {-45.5, -179.999999}, {89.99999, 179.99999},
      {12.004166666, 12.004166666}, {0.0083333333, 0.0083333333}};
  for (int k = 0; k < 1500; ++k) {
    double lat, lon;
    switch (k % 5) {
      case 0: lat = -90 + 180 * U01(); lon = -180 + 360 * U01(); break;
      case 1: lat = RI(181) - 90; lon = RI(361) - 180; break;
      case 2: lat = (RI(2) ? 1 : -1) * LogU(-7, 1.9); lon = (RI(2) ? 1 : -1) * LogU(-7, 2.2); break;
      case 3:  // whole seconds and tenths of seconds
        lat = (RI(2) ? 1 : -1) * (RI(90) + RI(60) / 60.0 + RI(600) / 36000.0);
        lon = (RI(2) ? 1 : -1) * (RI(180) + RI(60) / 60.0 + RI(600) / 36000.0);
        break;
      default:  // close to whole degrees and minutes
        lat = RI(181) - 90 + (RI(2) ? 1 : -1) * LogU(-9, -4);
        lon = RI(361) - 180 + (RI(2) ? 1 : -1) * LogU(-9, -4);
        if (lat > 90) lat = 90;
        if (lat < -90) lat = -90;
        if (lon > 180) lon = 180;
        if (lon < -180) lon = -180;
    }
    in.push_back({lat, lon});
  }
  using cyclus::toolkit::Position;
  for (auto& p : in) {
    Position pos(p.first, p.second);
    std::printf("POS %s %s %s %s %s %s %s\n", H(p.first).c_str(), H(p.second).c_str(),
                H(pos.latitude()).c_str(), H(pos.longitude()).c_str(),
                X(pos.ToString(Position::DEGREES)).c_str(),
                X(pos.ToString(Position::DEGREES_MINUTES)).c_str(),
                X(pos.ToString(Position::DEGREES_MINUTES_SECONDS)).c_str());
  }
  // The default argument.
  Position d(12.5, -7.25);
  std::printf("POSDEF %s\n", X(d.ToString()).c_str());
}

// ----------------------------------------------------------------- squash
static const int kSqNucs[] = {10010000, 80160000, 922340000, 922350000,
                              922380000, 942390000, 942410000, 551370000};

static CompMap RandComp() {
  CompMap v;
  int n = 1 + RI(5);
  for (int i = 0; i < n; ++i) v[kSqNucs[RI(8)]] = LogU(-4, 0);
  return v;
}

static void Squashes() {
  for (int n : kSqNucs) std::printf("MASS %d %s\n", n, H(pyne::atomic_mass(n)).c_str());
  for (int c = 0; c < 400; ++c) {
    int n = c == 0 ? 0 : 1 + RI(6);
    std::vector<Material::Ptr> ms;
    std::vector<Composition::Ptr> comps;
    std::string in;
    for (int i = 0; i < n; ++i) {
      int share = (!comps.empty() && RI(4) == 0) ? RI(static_cast<int>(comps.size())) : -1;
      CompMap v;
      if (share < 0) {
        v = RandComp();
        comps.push_back(Composition::CreateFromMass(v));
        share = static_cast<int>(comps.size()) - 1;
      }
      double q = LogU(-3, 3), uv = 10 * U01();
      ms.push_back(Material::CreateUntracked(q, comps[share], uv));
      in += " " + I(share) + " " + H(q) + " " + H(uv) + " " + M(comps[share]->mass());
    }
    std::string out = Try([&] {
      Material::Ptr m = cyclus::toolkit::Squash(ms);
      return H(m->quantity()) + " " + H(m->UnitValue()) + " " + M(m->comp()->mass());
    });
    std::printf("SQM %d %d%s | %s\n", c, n, in.c_str(), out.c_str());
  }
  for (int c = 0; c < 200; ++c) {
    int n = c == 0 ? 0 : 1 + RI(5);
    std::vector<cyclus::Resource::Ptr> ps;
    std::string in;
    for (int i = 0; i < n; ++i) {
      std::string qual = RI(8) == 0 ? "b" : "a";
      double q = LogU(-3, 3), uv = 10 * U01();
      ps.push_back(Product::CreateUntracked(q, qual));
      ps.back()->SetUnitValue(uv);
      in += " " + qual + " " + H(q) + " " + H(uv);
    }
    // The Resource overload, which dispatches to the Product one.
    std::string out = Try([&] {
      cyclus::Resource::Ptr r = cyclus::toolkit::Squash(ps);
      return H(r->quantity()) + " " + H(r->UnitValue());
    });
    std::printf("SQP %d %d%s | %s\n", c, n, in.c_str(), out.c_str());
  }
}

// ------------------------------------------------- CommodityRecipeContext
static std::string Set(const std::set<std::string>& s) {
  std::string o = I(static_cast<int>(s.size()));
  for (auto& x : s) o += " " + X(x);
  return o;
}

static void RecipeContexts() {
  std::vector<cyclus::Resource::Ptr> rs;
  for (int i = 0; i < 6; ++i) {
    rs.push_back(Product::CreateUntracked(1.0, "q"));
    std::printf("CRCR %d %d\n", i, rs.back()->obj_id());
  }
  const char* com[] = {"c0", "c1", "c2", "c3", ""};
  const char* rec[] = {"r0", "r1", "r2", "r3", ""};
  using cyclus::toolkit::CommodityRecipeContext;
  for (int c = 0; c < 200; ++c) {
    CommodityRecipeContext a, b;
    for (int k = 0; k < 40; ++k) {
      int op = RI(13);
      bool both = RI(5) != 0;
      std::string c1 = com[RI(5)], c2 = com[RI(5)], r1 = rec[RI(5)], r2 = rec[RI(5)];
      int ri = RI(6);
      std::string res;
      switch (op) {
        case 0:
          a.AddInCommod(c1, r1, c2, r2);
          if (both) b.AddInCommod(c1, r1, c2, r2);
          break;
        case 1:
          a.AddRsrc(c1, rs[ri]);
          if (both) b.AddRsrc(c1, rs[ri]);
          break;
        case 2:
          a.UpdateRsrc(c1, rs[ri]);
          if (both) b.UpdateRsrc(c1, rs[ri]);
          break;
        case 3:
          a.RemoveRsrc(rs[ri]);
          if (both) b.RemoveRsrc(rs[ri]);
          break;
        case 4:
          a.UpdateInRec(c1, r1);
          if (both) b.UpdateInRec(c1, r1);
          break;
        case 5: res = X(a.out_commod(c1)); break;
        case 6: res = X(a.in_recipe(c1)); break;
        case 7: res = X(a.out_recipe(c1)); break;
        case 8: res = X(a.commod(rs[ri])); break;
        case 9: res = Set(a.in_commods()) + " " + Set(a.out_commods()); break;
        case 10: res = I(a == b ? 1 : 0) + " " + I(a != b ? 1 : 0); break;
        case 11: {
          CommodityRecipeContext* cl = a.Clone();
          b = *cl;
          delete cl;
          break;
        }
        default: res = X(b.commod(rs[ri])); break;
      }
      std::printf("CRC %d %d %d %d %s %s %s %s %d | %s\n", c, k, op, both ? 1 : 0, X(c1).c_str(),
                  X(c2).c_str(), X(r1).c_str(), X(r2).c_str(), ri, X(res).c_str());
    }
  }
}

// ------------------------------------------- tracked materials and decay
class FakeContext : public cyclus::Context {
 public:
  FakeContext(cyclus::Timer* ti, cyclus::Recorder* rec) : cyclus::Context(ti, rec), t_(0) {}
  virtual int time() { return t_; }
  void set(int t) { t_ = t; }

 private:
  int t_;
};

// The smallest concrete facility: Material::Create needs a creator agent.
class StubFac : public cyclus::Facility {
 public:
  explicit StubFac(cyclus::Context* ctx) : cyclus::Facility(ctx) {}
  virtual ~StubFac() {}
  virtual cyclus::Agent* Clone() { return new StubFac(context()); }
  virtual void InitInv(cyclus::Inventories& inv) {}
  virtual cyclus::Inventories SnapshotInv() { return cyclus::Inventories(); }
  virtual void Snapshot(cyclus::DbInit di) {}
  void Tick() {}
  void Tock() {}
};

static const int kDecayNucs[] = {380900000, 390900000, 400900000, 551370000,
                                 561370000, 270600000, 280600000, 360850000,
                                 370850000, 842100000, 822060000, 942410000,
                                 952410000, 932370000, 922350000, 922380000};
static std::set<int> seen_nucs;

static CompMap DecayComp() {
  CompMap v;
  int n = 1 + RI(4);
  for (int i = 0; i < n; ++i) v[kDecayNucs[RI(16)]] = U01() + 1e-3;
  return v;
}

static void PrintPool(int c, int k, const std::vector<Material::Ptr>& pool,
                      const std::vector<int>& tracked) {
  for (size_t i = 0; i < pool.size(); ++i) {
    const Material::Ptr& m = pool[i];
    CompMap ms = m->comp_->mass();
    for (auto& kv : ms) seen_nucs.insert(kv.first);
    std::printf("TMS %d %d %zu %d %s %s %d %s\n", c, k, i, tracked[i], H(m->quantity()).c_str(),
                H(m->UnitValue()).c_str(), m->prev_decay_time(), M(ms).c_str());
  }
}

static void TrackedDecay() {
  const char* modes[] = {"never", "manual", "lazy"};
  for (int mode = 0; mode < 3; ++mode) {
    for (int c = 0; c < 30; ++c) {
      cyclus::Timer ti;
      cyclus::Recorder rec;
      FakeContext ctx(&ti, &rec);
      ctx.InitSim(cyclus::SimInfo(1200, 2015, 1, "", modes[mode]));
      StubFac fac(&ctx);
      int now = RI(3);
      ctx.set(now);
      std::vector<Material::Ptr> pool;
      std::vector<int> tracked;
      int cid = mode * 1000 + c;
      std::printf("TCASE %d %s %d\n", cid, modes[mode], now);
      for (int k = 0; k < 10; ++k) {
        int op = (pool.size() < 2) ? 0 : RI(7);
        int i = pool.empty() ? 0 : RI(static_cast<int>(pool.size()));
        int j = pool.empty() ? 0 : RI(static_cast<int>(pool.size()));
        std::string args, out;
        switch (op) {
          case 0: {  // create, usually tracked
            CompMap v = DecayComp();
            double q = LogU(-1, 3), uv = 10 * U01();
            int tr = RI(6) != 0;
            Composition::Ptr cp = Composition::CreateFromMass(v);
            pool.push_back(tr ? Material::Create(&fac, q, cp, cyclus::Package::unpackaged_name(), uv)
                              : Material::CreateUntracked(q, cp, uv));
            tracked.push_back(tr);
            args = I(tr) + " " + H(q) + " " + H(uv) + " " + M(v);
            out = "OK";
            break;
          }
          case 1: {  // advance the clock
            int r = RI(4);
            int dt = r == 0 ? 0 : (r == 1 ? 1 + RI(3) : (r == 2 ? 12 + RI(24) : 120 + RI(600)));
            now += dt;
            ctx.set(now);
            args = I(now);
            out = "OK";
            break;
          }
          case 2: {  // Decay(t)
            int r = RI(6);
            int t = r == 0 ? -1 : (r == 1 ? now : (r == 2 ? now + 1 + RI(3)
                    : (r == 3 ? pool[i]->prev_decay_time() - 1 - RI(3)
                    : (r == 4 ? pool[i]->prev_decay_time() + RI(1 + now - pool[i]->prev_decay_time())
                    : now))));
            Composition::Ptr before = pool[i]->comp_;
            args = I(static_cast<int>(i)) + " " + I(t);
            out = Try([&] {
              pool[i]->Decay(t);
              return std::string("OK");
            });
            out += pool[i]->comp_ != before ? " 1" : " 0";
            break;
          }
          case 3: {  // comp(): lazy decay on read
            Composition::Ptr before = pool[i]->comp_;
            args = I(static_cast<int>(i));
            out = Try([&] {
              pool[i]->comp();
              return std::string("OK");
            });
            out += pool[i]->comp_ != before ? " 1" : " 0";
            break;
          }
          case 4:
          case 5: {  // Absorb
            if (i == j) j = (j + 1) % static_cast<int>(pool.size());
            args = I(static_cast<int>(i)) + " " + I(j);
            out = Try([&] {
              pool[i]->Absorb(pool[j]);
              return std::string("OK");
            });
            break;
          }
          default: {  // ExtractQty
            double x = pool[i]->quantity() * U01() * 0.5;
            args = I(static_cast<int>(i)) + " " + H(x);
            out = Try([&] {
              Material::Ptr e = pool[i]->ExtractQty(x);
              pool.push_back(e);
              tracked.push_back(tracked[i]);
              return std::string("OK");
            });
            break;
          }
        }
        std::printf("TOP %d %d %d %s | %s\n", cid, k, op, args.c_str(), out.c_str());
        PrintPool(cid, k, pool, tracked);
      }
    }
  }
  std::printf("TDT %llu\n", static_cast<unsigned long long>(kDefaultTimeStepDur));
  for (int n : seen_nucs)
    std::printf("TNUC %d %s %s\n", n, H(pyne::decay_const(n)).c_str(),
                H(pyne::atomic_mass(n)).c_str());
}

int main() {
  std::setvbuf(stdout, nullptr, _IOLBF, 0);
  cyclus::Env::SetNucDataPath();
  cyclus::warn_limit = 0;
  pyne::USE_WARNINGS = false;
  std::printf("SEED %llu\n", static_cast<unsigned long long>(kSeed));
  Nucname();
  Positions();
  Squashes();
  RecipeContexts();
  TrackedDecay();
  return 0;
}
