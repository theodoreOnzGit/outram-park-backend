// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//
// Kernel differential harness: calls libcyclus built at the pinned commit
// (cyclus d4faab7) and prints inputs and outputs for the Rust replay in
// tests/cyclus_kernel_differential*.rs. Every routine exercised is cyclus's
// own, unmodified; no kernel is re-typed here.
//
// Output format: one record per line, first word a tag. Every double is
// printed as the 16 hex digits of its IEEE-754 bit pattern (function H), so
// the Rust side reads the identical value. A CompMap is printed as
// "<n> <nuc> <bits> ..." in map order. "E" marks a thrown exception.
//
// Inputs are generated here from std::mt19937_64 with the seed printed on
// the first line; doubles are formed as (u64 >> 11) * 2^-53 so the draw does
// not depend on the standard library's distribution classes.
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <limits>
#include <random>
#include <set>
#include <string>
#include <vector>

#include "comp_math.h"
#include "composition.h"
#include "context.h"
#include "env.h"
#include "error.h"
#include "material.h"
#include "product.h"
#include "pyne.h"
#include "toolkit/commodity.h"
#include "toolkit/mat_query.h"
#include "toolkit/position.h"
#include "toolkit/res_buf.h"
#include "toolkit/res_manip.h"
#include "toolkit/symbolic_function_factories.h"
#include "toolkit/symbolic_functions.h"
#include "toolkit/total_inv_tracker.h"
#include "uniform_taylor.h"

extern "C" {
#include "cram.hpp"
}

using cyclus::CompMap;
using cyclus::Composition;
using cyclus::Material;
using cyclus::Product;
using cyclus::Matrix;
using cyclus::Vector;

static const uint64_t kSeed = 20261201;
static std::mt19937_64 rng(kSeed);

static std::string H(double v) {
  uint64_t b;
  std::memcpy(&b, &v, 8);
  char s[20];
  std::snprintf(s, sizeof s, "%016llx", static_cast<unsigned long long>(b));
  return s;
}
static double U01() { return static_cast<double>(rng() >> 11) * 0x1.0p-53; }
static int RI(int n) { return static_cast<int>(rng() % static_cast<uint64_t>(n)); }
// Log-uniform magnitude in [10^lo, 10^hi].
static double LogU(double lo, double hi) {
  return std::pow(10.0, lo + (hi - lo) * U01());
}

static std::string M(const CompMap& m) {
  std::string s = std::to_string(m.size());
  for (auto& kv : m) s += " " + std::to_string(kv.first) + " " + H(kv.second);
  return s;
}

// Nuclides used for compositions. All have pyne atomic masses; the decay
// subset has pyne decay data.
static const int kPool[] = {
    10010000,  20040000,  30070000,  50100000,  60120000,  80160000,
    260560000, 270600000, 280600000, 360850000, 370850000, 380900000,
    390900000, 400900000, 551370000, 561370000, 812080000, 822060000,
    822080000, 842100000, 902320000, 922340000, 922350000, 922360000,
    922380000, 932370000, 942380000, 942390000, 942400000, 942410000,
    942420000, 952410000, 952420001, 962440000};
static const int kNPool = sizeof(kPool) / sizeof(kPool[0]);

static CompMap RandMap(int maxn, bool allow_zero) {
  CompMap m;
  int n = 1 + RI(maxn);
  for (int i = 0; i < n; ++i) {
    int nuc = kPool[RI(kNPool)];
    double v;
    int k = RI(10);
    if (allow_zero && k == 0)
      v = 0.0;
    else if (k == 1)
      v = LogU(-15, -9);
    else if (k == 2)
      v = LogU(3, 9);
    else
      v = U01();
    m[nuc] = v;
  }
  return m;
}

// ---------------------------------------------------------------- nucname
static void Nucname() {
  std::vector<int> ids = {
      0,          -1,         -922350000, 1,          92,        118,
      119,        1000,       922350,     922351,     92235,     95242,
      95642,      2350920,    10010000,   10000000,   10000001,  10070000,
      10080000,   20150000,   20140000,   922350000,  922350001, 922350002,
      922350006,  952420001,  920000000,  1132860000, 1152900000, 1172940000,
      1182940000, 1162930000, 2000000000, 2147483647, 1190000000, 10920000,
      80160000,   80000000,   999999999,  942390000,  1000000,   999999};
  for (int i = 0; i < 400; ++i) ids.push_back(static_cast<int>(rng() % 2147483648ULL));
  for (int i = 0; i < 400; ++i) {
    int z = 1 + RI(120), a = RI(1000), s = RI(10) < 7 ? 0 : RI(10);
    ids.push_back(z * 10000000 + a * 10000 + s);
  }
  for (int i = 0; i < 300; ++i) ids.push_back(RI(10000001));
  for (int n : ids) {
    std::string out = "NUC " + std::to_string(n);
    out += pyne::nucname::isnuclide(n) ? " 1" : " 0";
    try { out += " " + std::to_string(pyne::nucname::id(n)); } catch (...) { out += " E"; }
    try { out += " " + std::to_string(pyne::nucname::znum(n)); } catch (...) { out += " E"; }
    try { out += " " + std::to_string(pyne::nucname::anum(n)); } catch (...) { out += " E"; }
    try { out += " " + std::to_string(pyne::nucname::snum(n)); } catch (...) { out += " E"; }
    try { out += " " + pyne::nucname::name(n); } catch (...) { out += " E"; }
    std::printf("%s\n", out.c_str());
  }
}

// ------------------------------------------------------------ masses / comp
static void Masses() {
  for (int i = 0; i < kNPool; ++i)
    std::printf("MASS %d %s\n", kPool[i], H(pyne::atomic_mass(kPool[i])).c_str());
}

static void Compositions() {
  for (int c = 0; c < 400; ++c) {
    CompMap v = RandMap(8, true);
    std::printf("CIN %d %s\n", c, M(v).c_str());
    Composition::Ptr a = Composition::CreateFromAtom(v);
    std::printf("CA2M %d %s\n", c, M(a->mass()).c_str());
    Composition::Ptr m = Composition::CreateFromMass(v);
    std::printf("CM2A %d %s\n", c, M(m->atom()).c_str());
  }
  // Failure outcomes.
  std::vector<CompMap> bad;
  {
    CompMap m; m[922350000] = 1.0; m[920000000] = 1.0; bad.push_back(m);
  }
  {
    CompMap m; m[922350000] = -1e-300; bad.push_back(m);
  }
  {
    CompMap m; m[922350] = 1.0; bad.push_back(m);  // zzaaam key
  }
  {
    CompMap m; m[10080000] = 1.0; bad.push_back(m);  // A > 7Z
  }
  {
    CompMap m; m[922350000] = -0.0; bad.push_back(m);
  }
  {
    CompMap m; bad.push_back(m);  // empty
  }
  for (size_t i = 0; i < bad.size(); ++i) {
    int ea = 0, em = 0;
    try { Composition::CreateFromAtom(bad[i]); } catch (...) { ea = 1; }
    try { Composition::CreateFromMass(bad[i]); } catch (...) { em = 1; }
    std::printf("CERR %zu %d %d %s\n", i, ea, em, M(bad[i]).c_str());
  }
  for (int nuc : {922350000, 920000000, 952420001, 922350, -5}) {
    int e = 0;
    try { Composition::CreateFromNuclide(nuc); } catch (...) { e = 1; }
    std::printf("CNUC %d %d\n", nuc, e);
  }
}

// ---------------------------------------------------------------- comp_math
static void CompMath() {
  const double nan = std::numeric_limits<double>::quiet_NaN();
  for (int c = 0; c < 600; ++c) {
    CompMap a = RandMap(10, true), b = RandMap(10, true);
    if (c % 7 == 0) {
      for (auto& kv : b) kv.second = -kv.second;
    }
    if (c >= 590) a.begin()->second = nan;  // NaN edge cases
    std::printf("CMA %d %s\n", c, M(a).c_str());
    std::printf("CMB %d %s\n", c, M(b).c_str());
    std::printf("ADD %d %s\n", c, M(cyclus::compmath::Add(a, b)).c_str());
    std::printf("SUB %d %s\n", c, M(cyclus::compmath::Sub(a, b)).c_str());
    std::printf("SUM %d %s\n", c, H(cyclus::compmath::Sum(a)).c_str());
    double val = (c % 5 == 0) ? 1.0 : LogU(-3, 3);
    CompMap n = a;
    cyclus::compmath::Normalize(&n, val);
    std::printf("NORM %d %s %s\n", c, H(val).c_str(), M(n).c_str());
    double thr = (c % 11 == 0) ? -1e-3 : (c % 3 == 0 ? 0.0 : LogU(-12, 0));
    CompMap t = a;
    try {
      cyclus::compmath::ApplyThreshold(&t, thr);
      std::printf("THR %d %s %s\n", c, H(thr).c_str(), M(t).c_str());
    } catch (...) {
      std::printf("THR %d %s E\n", c, H(thr).c_str());
    }
    std::printf("FLAGS %d %d %d %d\n", c, cyclus::compmath::ValidNucs(a) ? 1 : 0,
                cyclus::compmath::AllPositive(a) ? 1 : 0,
                cyclus::compmath::AllPositive(b) ? 1 : 0);
    // AlmostEq against a perturbed copy of a, and against b.
    CompMap p = a;
    for (auto& kv : p) {
      int k = RI(4);
      if (k == 1) kv.second *= 1 + 1e-9;
      if (k == 2) kv.second *= 1 + 1e-3;
      if (k == 3 && RI(3) == 0) kv.second = 0.0;
    }
    if (RI(10) == 0) p[kPool[RI(kNPool)]] = 0.5;
    std::printf("CMP %d %s\n", c, M(p).c_str());
    for (double th : {0.0, 1e-12, 1e-6, 1e-2, 2.0, -1.0}) {
      std::string r;
      try {
        r = cyclus::compmath::AlmostEq(a, p, th) ? "1" : "0";
        r += cyclus::compmath::AlmostEq(a, b, th) ? "1" : "0";
      } catch (...) { r = "E"; }
      std::printf("AEQ %d %s %s\n", c, H(th).c_str(), r.c_str());
    }
  }
  // ValidNucs on non-id-form keys.
  for (int k : {922350, 92235, 2350920, 92, 920000000, 10080000}) {
    CompMap m; m[k] = 1.0;
    std::printf("VALID %d %d\n", k, cyclus::compmath::ValidNucs(m) ? 1 : 0);
  }
}

// ----------------------------------------------------------------- material
static void PrintMat(const char* tag, int step, int idx, Material::Ptr m) {
  std::printf("%s %d %d %s %s %s | %s\n", tag, step, idx, H(m->quantity()).c_str(),
              H(m->UnitValue()).c_str(), M(m->comp()->mass()).c_str(),
              M(m->comp()->atom()).c_str());
}

static std::vector<Composition::Ptr> MakePool(const char* tag, int n) {
  std::vector<Composition::Ptr> pool;
  for (int k = 0; k < n; ++k) {
    CompMap v = RandMap(6, false);
    std::printf("%s %d %s\n", tag, k, M(v).c_str());
    pool.push_back(Composition::CreateFromMass(v));
  }
  return pool;
}

static void Materials() {
  std::vector<Composition::Ptr> pool = MakePool("MPOOL", 12);
  for (int seq = 0; seq < 60; ++seq) {
    std::vector<Material::Ptr> ms;
    int nstart = 2 + RI(3);
    for (int i = 0; i < nstart; ++i) {
      int k = RI(12);
      double q = LogU(-1, 4), uv = LogU(-2, 2);
      std::printf("MNEW %d %d %s %s\n", seq, k, H(q).c_str(), H(uv).c_str());
      ms.push_back(Material::CreateUntracked(q, pool[k], uv));
    }
    for (int step = 0; step < 25; ++step) {
      int op = RI(4);
      int i = RI(ms.size());
      if (op == 0) {
        double q = ms[i]->quantity() * 1.2 * U01();
        try {
          Material::Ptr x = ms[i]->ExtractQty(q);
          ms.push_back(x);
          std::printf("MOP %d %d XQ %d %s OK\n", seq, step, i, H(q).c_str());
        } catch (...) {
          std::printf("MOP %d %d XQ %d %s E\n", seq, step, i, H(q).c_str());
        }
      } else if (op == 1) {
        int k = RI(12);
        double q = ms[i]->quantity() * (RI(3) == 0 ? 1.1 * U01() : 0.05 * U01());
        try {
          Material::Ptr x = ms[i]->ExtractComp(q, pool[k]);
          ms.push_back(x);
          std::printf("MOP %d %d XC %d %d %s OK\n", seq, step, i, k, H(q).c_str());
        } catch (...) {
          std::printf("MOP %d %d XC %d %d %s E\n", seq, step, i, k, H(q).c_str());
        }
      } else if (op == 2 && ms.size() > 1) {
        int j = RI(ms.size() - 1);
        if (j >= i) ++j;
        ms[i]->Absorb(ms[j]);
        ms.erase(ms.begin() + j);
        std::printf("MOP %d %d AB %d %d OK\n", seq, step, i, j);
      } else {
        int k = RI(12);
        ms[i]->Transmute(pool[k]);
        std::printf("MOP %d %d TR %d %d OK\n", seq, step, i, k);
      }
      for (size_t m = 0; m < ms.size(); ++m) PrintMat("MST", seq * 100 + step, m, ms[m]);
    }
  }
  // P7: distinct upstream objects holding equal values.
  for (int c = 0; c < 100; ++c) {
    CompMap v = RandMap(6, false);
    double q = LogU(0, 3), x = q * U01() * 0.5;
    std::printf("MDUP %d %s %s %s\n", c, H(q).c_str(), H(x).c_str(), M(v).c_str());
    Composition::Ptr c1 = Composition::CreateFromMass(v);
    Composition::Ptr c2 = Composition::CreateFromMass(v);
    Material::Ptr m = Material::CreateUntracked(q, c1, 1.0);
    Material::Ptr e = m->ExtractComp(x, c2);
    PrintMat("MDUPX", c, 0, m);
    Material::Ptr o = Material::CreateUntracked(x, c2, 1.0);
    Material::Ptr n = Material::CreateUntracked(q, c1, 1.0);
    n->Absorb(o);
    PrintMat("MDUPA", c, 0, n);
  }
  // P8: acceptance edge cases.
  {
    Material::Ptr m = Material::CreateUntracked(10.0, pool[0]);
    std::printf("MDEF %s\n", H(m->UnitValue()).c_str());
    int e = 0;
    try { m->ExtractQty(-1.0); } catch (...) { e = 1; }
    std::printf("MNEG %d %s\n", e, H(m->quantity()).c_str());
    Material::Ptr z1 = Material::CreateUntracked(0.0, pool[1], 3.0);
    Material::Ptr z2 = Material::CreateUntracked(0.0, pool[2], 5.0);
    z1->Absorb(z2);
    std::printf("MZERO %s %s\n", H(z1->quantity()).c_str(), H(z1->UnitValue()).c_str());
  }
}

static void Products() {
  const char* quals[] = {"MWh", "SWU", "power"};
  for (int seq = 0; seq < 40; ++seq) {
    std::vector<Product::Ptr> ps;
    for (int i = 0; i < 3; ++i) {
      double q = LogU(-1, 4), uv = LogU(-2, 2);
      int k = RI(3);
      std::printf("PNEW %d %d %s %s\n", seq, k, H(q).c_str(), H(uv).c_str());
      Product::Ptr p = Product::CreateUntracked(q, quals[k]);
      p->SetUnitValue(uv);
      ps.push_back(p);
    }
    for (int step = 0; step < 20; ++step) {
      int i = RI(ps.size());
      if (RI(2) == 0 || ps.size() < 2) {
        double q = ps[i]->quantity() * 1.2 * U01();
        try {
          // Upstream defect: ResTracker::Extract returns early for an untracked
          // source and leaves the child tracked_ = true with a NULL context, so
          // any later Extract/Absorb on the child dereferences NULL (segfault,
          // observed). Clone() returns an untracked copy with the same
          // quantity, quality and unit value; no arithmetic is changed.
          ps.push_back(boost::dynamic_pointer_cast<Product>(ps[i]->Extract(q)->Clone()));
          std::printf("POP %d %d X %d %s OK\n", seq, step, i, H(q).c_str());
        } catch (...) {
          std::printf("POP %d %d X %d %s E\n", seq, step, i, H(q).c_str());
        }
      } else {
        int j = RI(ps.size() - 1);
        if (j >= i) ++j;
        try {
          ps[i]->Absorb(ps[j]);
          ps.erase(ps.begin() + j);
          std::printf("POP %d %d AB %d %d OK\n", seq, step, i, j);
        } catch (...) {
          std::printf("POP %d %d AB %d %d E\n", seq, step, i, j);
        }
      }
      for (size_t m = 0; m < ps.size(); ++m)
        std::printf("PST %d %zu %s %s %s\n", seq * 100 + step, m,
                    H(ps[m]->quantity()).c_str(), H(ps[m]->UnitValue()).c_str(),
                    ps[m]->quality().c_str());
    }
  }
  Product::Ptr p = Product::CreateUntracked(5.0, "MWh");
  std::printf("PDEF %s\n", H(p->UnitValue()).c_str());
  int e = 0;
  try { p->Extract(-1.0); } catch (...) { e = 1; }
  std::printf("PNEG %d %s\n", e, H(p->quantity()).c_str());
  Product::Ptr z1 = Product::CreateUntracked(0.0, "MWh");
  z1->SetUnitValue(2.0);
  Product::Ptr z2 = Product::CreateUntracked(0.0, "MWh");
  z2->SetUnitValue(4.0);
  z1->Absorb(z2);
  std::printf("PZERO %s\n", H(z1->UnitValue()).c_str());
}

// ------------------------------------------------------------------ ResBuf
static std::string Quants(const std::vector<Material::Ptr>& v) {
  std::string s = std::to_string(v.size());
  for (auto& m : v) s += " " + H(m->quantity());
  return s;
}

static void ResBufs() {
  using cyclus::toolkit::ResBuf;
  std::vector<Composition::Ptr> pool = MakePool("RPOOL", 6);
  for (int seq = 0; seq < 80; ++seq) {
    ResBuf<Material> b;
    double cap = RI(4) == 0 ? INFINITY : LogU(1, 4);
    try {
      b.capacity(cap);
      std::printf("RCAP0 %d %s OK\n", seq, H(cap).c_str());
    } catch (...) {
      std::printf("RCAP0 %d %s E\n", seq, H(cap).c_str());
    }
    for (int step = 0; step < 30; ++step) {
      int op = RI(9);
      int st = seq * 100 + step;
      std::string out;
      if (op <= 1) {
        int k = RI(6);
        double q = (RI(8) == 0) ? b.space() + 1e-7 * U01() : LogU(-1, 3);
        std::printf("RIN %d PUSH %d %s\n", st, k, H(q).c_str());
        try { b.Push(Material::CreateUntracked(q, pool[k], 1.0)); out = "OK"; }
        catch (...) { out = "E"; }
      } else if (op == 2) {
        int n = 1 + RI(3);
        std::vector<Material::Ptr> v;
        std::string in;
        for (int i = 0; i < n; ++i) {
          int k = RI(6);
          double q = LogU(-1, 3);
          in += " " + std::to_string(k) + " " + H(q);
          v.push_back(Material::CreateUntracked(q, pool[k], 1.0));
        }
        std::printf("RIN %d PUSHV %d%s\n", st, n, in.c_str());
        try { b.Push(v); out = "OK"; } catch (...) { out = "E"; }
      } else if (op == 3) {
        double q = b.quantity() * 1.1 * U01();
        if (RI(10) == 0) q = -1.0;
        std::printf("RIN %d POPQ %s\n", st, H(q).c_str());
        try { out = "OK " + Quants(b.PopVector(q)); } catch (...) { out = "E"; }
      } else if (op == 4) {
        double q = b.quantity() * (RI(2) ? 1.0 + 1e-8 * U01() : U01());
        double eps = RI(2) ? 1e-6 : 1e-12;
        std::printf("RIN %d POPE %s %s\n", st, H(q).c_str(), H(eps).c_str());
        try {
          Material::Ptr m = b.Pop(q, eps);
          out = "OK " + H(m->quantity()) + " " + M(m->comp()->mass());
        } catch (...) { out = "E"; }
      } else if (op == 5) {
        int n = RI(b.count() + 2);
        std::printf("RIN %d POPN %d\n", st, n);
        try { out = "OK " + Quants(b.PopN(n)); } catch (...) { out = "E"; }
      } else if (op == 6) {
        std::printf("RIN %d POP\n", st);
        try { out = "OK " + H(b.Pop()->quantity()); } catch (...) { out = "E"; }
      } else if (op == 7) {
        std::printf("RIN %d POPB\n", st);
        try { out = "OK " + H(b.PopBack()->quantity()); } catch (...) { out = "E"; }
      } else {
        double c = b.quantity() * (0.9 + 0.2 * U01());
        std::printf("RIN %d CAP %s\n", st, H(c).c_str());
        try { b.capacity(c); out = "OK"; } catch (...) { out = "E"; }
      }
      std::printf("ROUT %d %s\n", st, out.c_str());
      std::printf("RST %d %d %s %s %s\n", st, b.count(), H(b.quantity()).c_str(),
                  H(b.capacity()).c_str(), H(b.space()).c_str());
    }
  }
  // P11 edge cases.
  {
    ResBuf<Material> b;
    int e = 0;
    try { b.capacity(std::numeric_limits<double>::quiet_NaN()); } catch (...) { e = 1; }
    std::printf("RNAN %d\n", e);
  }
}

// ---------------------------------------------------------- TotalInvTracker
static void Trackers() {
  using cyclus::toolkit::ResBuf;
  using cyclus::toolkit::TotalInvTracker;
  std::vector<Composition::Ptr> pool = MakePool("TPOOL", 3);
  for (int c = 0; c < 200; ++c) {
    int nb = 1 + RI(3);
    std::vector<ResBuf<Material>*> bufs;
    std::string in;
    for (int i = 0; i < nb; ++i) {
      ResBuf<Material>* b = new ResBuf<Material>();
      double cap = RI(5) == 0 ? INFINITY : LogU(1, 3);
      b->capacity(cap);
      int np = RI(4);
      in += " " + H(cap) + " " + std::to_string(np);
      for (int j = 0; j < np; ++j) {
        double q = b->space() * U01() * 0.5;
        in += " " + H(q);
        b->Push(Material::CreateUntracked(q, pool[RI(3)], 1.0));
      }
      bufs.push_back(b);
    }
    double mx = RI(4) == 0 ? std::numeric_limits<double>::max() : LogU(0, 3);
    std::printf("TIN %d %s %d%s\n", c, H(mx).c_str(), nb, in.c_str());
    TotalInvTracker t(bufs, mx);
    std::string out = H(t.quantity()) + " " + H(t.capacity()) + " " +
                      H(t.total_capacity_bufs()) + " " + H(t.space()) + " " +
                      (t.empty() ? "1" : "0");
    for (auto* b : bufs) out += " " + H(t.constrained_buf_space(b));
    double nc = t.quantity() * (0.9 + 0.2 * U01());
    try { t.set_capacity(nc); out += " OK"; } catch (...) { out += " E"; }
    std::printf("TOUT %d %s %s %s\n", c, H(nc).c_str(), out.c_str(),
                H(t.tracker_capacity()).c_str());
    for (auto* b : bufs) delete b;
  }
}

// ----------------------------------------------------------------- MatQuery
static void MatQueries() {
  for (int c = 0; c < 300; ++c) {
    CompMap v = RandMap(8, true);
    if (cyclus::compmath::Sum(v) == 0) v[922380000] = 1.0;
    double q = (c % 50 == 0) ? 1.0 : LogU(-2, 4);
    std::printf("QIN %d %s %s\n", c, H(q).c_str(), M(v).c_str());
    Material::Ptr m = Material::CreateUntracked(q, Composition::CreateFromMass(v), 1.0);
    cyclus::toolkit::MatQuery mq(m);
    std::string out;
    std::set<int> s;
    for (int i = 0; i < kNPool; ++i) {
      int nuc = kPool[i];
      out += " " + H(mq.mass_frac(nuc)) + " " + H(mq.atom_frac(nuc)) + " " + H(mq.mass(nuc)) +
             " " + H(mq.moles(nuc));
      if (RI(3) == 0) s.insert(nuc);
    }
    std::printf("QOUT %d%s\n", c, out.c_str());
    std::string ss = std::to_string(s.size());
    for (int n : s) ss += " " + std::to_string(n);
    std::printf("QSET %d %s %s %s\n", c, H(mq.mass_frac(s)).c_str(), H(mq.atom_frac(s)).c_str(),
                ss.c_str());
    CompMap w = RandMap(4, false);
    if (RI(2) == 0) {  // a sub-composition of v, so Amount is non-zero
      w.clear();
      for (auto& kv : v) if (RI(2) == 0) w[kv.first] = U01();
      if (w.empty()) w[v.begin()->first] = 1.0;
    }
    std::printf("QAMT %d %s %s\n", c, H(mq.Amount(Composition::CreateFromMass(w))).c_str(),
                M(w).c_str());
    CompMap p = v;
    for (auto& kv : p) if (RI(3) == 0) kv.second *= 1 + 1e-7;
    Material::Ptr o = Material::CreateUntracked(q, Composition::CreateFromMass(p), 1.0);
    std::string r;
    for (double th : {1e-12, 1e-6, 1e-3}) r += mq.AlmostEq(o, th) ? "1" : "0";
    std::printf("QAEQ %d %s %s\n", c, r.c_str(), M(p).c_str());
  }
}

// ----------------------------------------------------------------- Position
static void Positions() {
  using cyclus::toolkit::Position;
  std::vector<std::pair<double, double>> in = {
      {0, 0}, {90, 180}, {-90, -180}, {90, 0}, {-90, 0}, {0, 90}, {0, -90},
      {51.5074, -0.1278}, {48.8566, 2.3522}, {1.3521, 103.8198}, {0, 180},
      {0, -180}, {45, 45}, {-45, -135}, {91, 0}, {0, 181}, {-90.0000001, 0},
      {1e-9, 1e-9}, {0, 0}};
  for (int i = 0; i < 600; ++i) {
    double lat = -90 + 180 * U01(), lon = -180 + 360 * U01();
    if (i % 10 == 0) { lat = in.back().first + 1e-4 * U01(); lon = in.back().second; }
    in.push_back({lat, lon});
  }
  std::vector<Position> ps;
  for (auto& ll : in) {
    Position p(ll.first, ll.second);
    std::printf("POS %s %s %s %s\n", H(ll.first).c_str(), H(ll.second).c_str(),
                H(p.latitude()).c_str(), H(p.longitude()).c_str());
    ps.push_back(p);
  }
  for (size_t i = 0; i + 1 < ps.size(); ++i)
    std::printf("DIST %zu %s %s\n", i, H(ps[i].Distance(ps[i + 1])).c_str(),
                H(ps[i + 1].Distance(ps[i])).c_str());
}

// ----------------------------------------------------------------- symbolic
static void Symbolic() {
  using namespace cyclus::toolkit;
  std::vector<double> xs = {0.0, -0.0, 1.0, -1.0, 1e-300, 1e300, 700, -745};
  for (int i = 0; i < 40; ++i) xs.push_back(-100 + 200 * U01());
  for (int i = 0; i < 10; ++i) xs.push_back(static_cast<double>(RI(1200)));
  std::string sx = std::to_string(xs.size());
  for (double x : xs) sx += " " + H(x);
  std::printf("SX %s\n", sx.c_str());
  for (int f = 0; f < 60; ++f) {
    double a = -10 + 20 * U01(), b = -10 + 20 * U01();
    LinearFunction lf(a, b);
    std::string o;
    for (double x : xs) o += " " + H(lf.value(x));
    std::printf("SLIN %d %s %s%s\n", f, H(a).c_str(), H(b).c_str(), o.c_str());
    double c = -10 + 20 * U01(), e = -2 + 4 * U01(), i = -10 + 20 * U01();
    if (f < 5) e = (f - 2) * 0.5;
    ExponentialFunction ef(c, e, i);
    o.clear();
    for (double x : xs) o += " " + H(ef.value(x));
    std::printf("SEXP %d %s %s %s%s\n", f, H(c).c_str(), H(e).c_str(), H(i).c_str(), o.c_str());
  }
  // Piecewise via the factory; pieces alternate linear/exponential.
  for (int f = 0; f < 40; ++f) {
    PiecewiseFunctionFactory pf;
    int n = 1 + RI(5);
    double start = -50 + 20 * U01();
    bool cont = f % 2 == 1;
    std::string in;
    for (int k = 0; k < n; ++k) {
      double p1 = -2 + 4 * U01(), p2 = -5 + 10 * U01();
      int kind = RI(2);
      SymFunction::Ptr fn;
      if (kind == 0) fn = SymFunction::Ptr(new LinearFunction(p1, p2));
      else fn = SymFunction::Ptr(new ExponentialFunction(p2, p1 * 0.05, p1));
      pf.AddFunction(fn, start, cont);
      in += " " + std::to_string(kind) + " " + H(p1) + " " + H(p2) + " " + H(start);
      start += 1 + 30 * U01();
    }
    SymFunction::Ptr pw = pf.GetFunctionPtr("");
    std::string o;
    for (double x : xs) o += " " + H(pw->value(x));
    std::printf("SPW %d %d %d%s |%s\n", f, cont ? 1 : 0, n, in.c_str(), o.c_str());
  }
  // AddFunction ordering failure.
  PiecewiseFunctionFactory pf;
  pf.AddFunction(SymFunction::Ptr(new LinearFunction(1, 0)), 5.0);
  int e = 0;
  try { pf.AddFunction(SymFunction::Ptr(new LinearFunction(1, 0)), 5.0); } catch (...) { e = 1; }
  std::printf("SPWERR %d\n", e);
}

// ---------------------------------------------------------------- commodity
static void Commodities() {
  std::vector<std::string> ss = {"", "a", "A", "ab", "a b", "natl_u", "natl_u2", "Natl_u",
                                 "\xc3\xa9", "e", "\xe2\x82\xac", "zz", "z"};
  for (int i = 0; i < 50; ++i) {
    std::string s;
    int n = RI(6);
    for (int j = 0; j < n; ++j) {
      int k = RI(20);
      if (k == 0) s += "\xc3\xa9";
      else s += static_cast<char>(32 + RI(95));
    }
    ss.push_back(s);
  }
  cyclus::toolkit::CommodityCompare cmp;
  for (size_t i = 0; i < ss.size(); ++i) {
    std::string hex;
    for (unsigned char ch : ss[i]) {
      char b[3];
      std::snprintf(b, 3, "%02x", ch);
      hex += b;
    }
    std::string r;
    for (size_t j = 0; j < ss.size(); ++j) {
      cyclus::toolkit::Commodity a(ss[i]), b(ss[j]);
      r += cmp(a, b) ? (a == b ? '?' : '<') : (a == b ? '=' : '>');
    }
    std::printf("COM %zu x%s %s\n", i, hex.c_str(), r.c_str());
  }
}

// -------------------------------------------------------------------- decay
static const int kDecayNucs[] = {380900000, 390900000, 400900000, 551370000,
                                 561370000, 270600000, 280600000, 360850000,
                                 370850000, 842100000, 822060000, 942410000,
                                 952410000, 932370000, 922350000, 922380000};

static void Decay() {
  // Chain data, for the port's DecayChain.
  for (int nuc : kDecayNucs) {
    std::printf("DC %d %s %s\n", nuc, H(pyne::decay_const(nuc)).c_str(),
                H(pyne::half_life(nuc)).c_str());
    for (int c : pyne::decay_children(nuc))
      std::printf("BR %d %d %s\n", nuc, c, H(pyne::branch_ratio(nuc, c)).c_str());
  }
  // Every daughter's own data and mass, so the port's closure has them.
  std::set<int> seen;
  for (int nuc : kDecayNucs) seen.insert(nuc);
  std::vector<int> todo(seen.begin(), seen.end());
  while (!todo.empty()) {
    int n = todo.back();
    todo.pop_back();
    for (int c : pyne::decay_children(n)) {
      if (seen.count(c)) continue;
      seen.insert(c);
      todo.push_back(c);
      std::printf("DC %d %s %s\n", c, H(pyne::decay_const(c)).c_str(),
                  H(pyne::half_life(c)).c_str());
      for (int g : pyne::decay_children(c))
        std::printf("BR %d %d %s\n", c, g, H(pyne::branch_ratio(c, g)).c_str());
    }
  }
  for (int n : seen) std::printf("DMASS %d %s\n", n, H(pyne::atomic_mass(n)).c_str());
  // The live decay path (Composition::NewDecay) does not read
  // pyne::decay_const: it uses the decay matrix compiled into cram.c. Export
  // every entry (row nuclide, column nuclide, value) whose column is one of
  // the nuclides above: the diagonal is -lambda, an off-diagonal entry
  // (i, j) is the rate of j feeding i.
  for (int k = 0; k < pyne_cram_transmute_info.nnz; ++k) {
    int i = pyne_cram_transmute_info.i[k], j = pyne_cram_transmute_info.j[k];
    int ni = pyne_cram_transmute_info.nucids[i], nj = pyne_cram_transmute_info.nucids[j];
    if (seen.count(nj))
      std::printf("CRAMM %d %d %s\n", ni, nj, H(pyne_cram_transmute_info.decay_matrix[k]).c_str());
  }
  std::printf("DSTEP %llu\n", static_cast<unsigned long long>(kDefaultTimeStepDur));
  // Material::Decay on untracked materials.
  for (int c = 0; c < 60; ++c) {
    CompMap v;
    int n = 1 + RI(4);
    int set = c % 3;  // 0: any, 1: slow only (Cs/Ba/Co/Ni/Kr/U), 2: fast chain
    for (int i = 0; i < n; ++i) {
      int nuc;
      if (set == 1) {
        const int slow[] = {551370000, 561370000, 922350000, 922380000, 280600000};
        nuc = slow[RI(5)];
      } else if (set == 2) {
        const int fast[] = {380900000, 390900000, 842100000};
        nuc = fast[RI(3)];
      } else {
        nuc = kDecayNucs[RI(16)];
      }
      v[nuc] = U01();
    }
    double q = LogU(0, 3);
    int t = (c % 4 == 0) ? 1 : (c % 4 == 1 ? 12 : (c % 4 == 2 ? 120 : 0));
    Material::Ptr m = Material::CreateUntracked(q, Composition::CreateFromMass(v), 1.0);
    Composition::Ptr before = m->comp();
    m->Decay(t);
    int decayed = m->comp() != before ? 1 : 0;
    std::printf("DMAT %d %d %s %s => %d %s %d %s\n", c, t, H(q).c_str(), M(v).c_str(), decayed,
                H(m->quantity()).c_str(), m->prev_decay_time(), M(m->comp()->mass()).c_str());
  }
  // UniformTaylor::MatrixExpSolver on random lower-triangular decay matrices.
  for (int c = 0; c < 80; ++c) {
    int n = 1 + RI(5);
    Matrix a(n, n);
    std::vector<double> lam(n);
    std::string in = std::to_string(n);
    for (int j = 0; j < n; ++j) lam[j] = (j == n - 1 && RI(2)) ? 0.0 : LogU(-3, 0);
    for (int j = 0; j < n; ++j) {
      a(j + 1, j + 1) = -lam[j];  // LMatrix is 1-based
      double left = 1.0;
      for (int i = j + 1; i < n; ++i) {
        double br = (i == n - 1) ? left : left * U01();
        left -= br;
        a(i + 1, j + 1) = br * lam[j];
      }
    }
    for (int i = 0; i < n; ++i)
      for (int j = 0; j < n; ++j) in += " " + H(static_cast<double>(a(i + 1, j + 1)));
    Vector x0(n, 1);
    for (int i = 0; i < n; ++i) {
      x0(i + 1, 1) = U01();
      in += " " + H(static_cast<double>(x0(i + 1, 1)));
    }
    double t = LogU(-1, 1.3);
    std::string out;
    try {
      Vector x = cyclus::UniformTaylor::MatrixExpSolver(a, x0, t);
      for (int i = 0; i < n; ++i) out += " " + H(static_cast<double>(x(i + 1, 1)));
    } catch (...) { out = " E"; }
    std::printf("TAY %d %s %s |%s\n", c, H(t).c_str(), in.c_str(), out.c_str());
  }
}

// -------------------------------------------------------------------- libm
// The math library calls the ported kernels make (Position::Distance,
// ExponentialFunction), on random arguments, to attribute any ulp
// difference to the library rather than to the kernel's own arithmetic.
static void Libm() {
  for (int i = 0; i < 4000; ++i) {
    double x = -3.5 + 7.0 * U01();
    double y = U01(), z = U01();
    double e = -745.0 + 1454.0 * U01();
    if (i % 4 == 0) e = -20 + 40 * U01();
    std::printf("LIBM %s %s %s %s %s %s %s %s %s %s\n", H(x).c_str(), H(std::sin(x)).c_str(),
                H(std::cos(x)).c_str(), H(y).c_str(), H(z).c_str(), H(std::atan2(y, z)).c_str(),
                H(std::pow(x, 2)).c_str(), H(std::sqrt(y)).c_str(), H(e).c_str(),
                H(std::exp(e)).c_str());
  }
}

// ------------------------------------------------- same-object compositions
// The counterpart of MDUP: the extracted / absorbed composition is the SAME
// upstream object as the material's own, so upstream's `comp_ != c` pointer
// test short-circuits the arithmetic. Drawn after every other section so the
// earlier inputs are unchanged.
static void MaterialsSameObject() {
  for (int c = 0; c < 100; ++c) {
    CompMap v = RandMap(6, false);
    double q = LogU(0, 3), x = q * U01() * 0.5;
    std::printf("MSAME %d %s %s %s\n", c, H(q).c_str(), H(x).c_str(), M(v).c_str());
    Composition::Ptr c1 = Composition::CreateFromMass(v);
    Material::Ptr m = Material::CreateUntracked(q, c1, 1.0);
    Material::Ptr e = m->ExtractComp(x, c1);
    PrintMat("MSAMEX", c, 0, m);
    PrintMat("MSAMEXE", c, 0, e);
    Material::Ptr o = Material::CreateUntracked(x, c1, 1.0);
    Material::Ptr n = Material::CreateUntracked(q, c1, 1.0);
    n->Absorb(o);
    PrintMat("MSAMEA", c, 0, n);
  }
}

int main() {
  std::setvbuf(stdout, nullptr, _IOLBF, 0);
  cyclus::Env::SetNucDataPath();
  cyclus::warn_limit = 0;   // silence cyclus warnings
  pyne::USE_WARNINGS = false;  // pyne prints its warnings to stdout
  std::printf("SEED %llu\n", static_cast<unsigned long long>(kSeed));
  Nucname();
  Masses();
  Compositions();
  CompMath();
  Materials();
  Products();
  ResBufs();
  Trackers();
  MatQueries();
  Positions();
  Symbolic();
  Commodities();
  Decay();
  Libm();
  MaterialsSameObject();
  return 0;
}
