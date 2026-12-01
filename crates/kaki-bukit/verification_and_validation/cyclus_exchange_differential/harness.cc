// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//
// Exchange-kernel differential harness: calls libcyclus built at the pinned
// commit d4faab7 (cyc_limits, ExchangeGraph, GreedySolver,
// GreedyPreconditioner, ExchangeTranslator, Request/BidPortfolio,
// CapacityConstraint, ExchangeContext), unmodified, on inputs it generates
// itself from a fixed-seed std::mt19937_64. Every input and output double is
// printed as its exact 64-bit pattern (16 hex digits) so the Rust side
// (tests/cyclus_exchange_differential.rs) replays identical inputs.
//
// The only C++ written here that computes anything is input construction,
// output formatting, and two test converters (Scaled, Constant) that are the
// *inputs* of the translation cases: they are the C++ functor counterparts of
// the port's Converter::Scaled / Converter::Constant, in the same operation
// order (c * qty, c). No kernel is re-typed.
//
// Build/run: build_and_run.sh. Output: out.txt (committed).
#include <cinttypes>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <limits>
#include <map>
#include <random>
#include <set>
#include <string>
#include <vector>

#include <boost/math/special_functions/next.hpp>

#include "bid.h"
#include "bid_portfolio.h"
#include "capacity_constraint.h"
#include "context.h"
#include "cyc_limits.h"
#include "error.h"
#include "exchange_context.h"
#include "exchange_graph.h"
#include "exchange_translator.h"
#include "facility.h"
#include "greedy_preconditioner.h"
#include "greedy_solver.h"
#include "product.h"
#include "recorder.h"
#include "request.h"
#include "request_portfolio.h"
#include "timer.h"
#include "trade.h"

using namespace cyclus;

static const uint64_t SEED = 0x6379636c75735845ULL;  // "cyclusXE"
static std::mt19937_64 rng(SEED);
static const double DMAX = std::numeric_limits<double>::max();

static uint64_t B(double x) {
  uint64_t u;
  std::memcpy(&u, &x, 8);
  return u;
}
static double D(uint64_t u) {
  double x;
  std::memcpy(&x, &u, 8);
  return x;
}
static double U01() { return std::uniform_real_distribution<double>(0.0, 1.0)(rng); }
static double Uab(double a, double b) { return std::uniform_real_distribution<double>(a, b)(rng); }
static int Ui(int a, int b) { return std::uniform_int_distribution<int>(a, b)(rng); }
static double ulp_move(double x, int k) {
  for (int i = 0; i < k; ++i) x = std::nextafter(x, DMAX);
  for (int i = 0; i < -k; ++i) x = std::nextafter(x, -DMAX);
  return x;
}

// ---------------------------------------------------------------- limits ---
static void Lim(double a, double b) {
  std::printf("lim %016" PRIx64 " %016" PRIx64 " %d %d ", B(a), B(b),
              AlmostEq(a, b) ? 1 : 0, IsNegative(a) ? 1 : 0);
  try {
    double d = boost::math::float_distance(a, b);
    std::printf("%016" PRIx64 "\n", B(d));
  } catch (std::exception& e) {
    std::printf("THROW\n");
  }
}

static void LimitsSection() {
  std::printf("eps %016" PRIx64 "\n", B(eps()));
  std::printf("eps_rsrc %016" PRIx64 "\n", B(eps_rsrc()));
  std::vector<double> pts = {0.0, -0.0, 1.0, -1.0, 2.0, -2.0, 4.0, 3.0, -3.0,
                             1e-6, -1e-6, 2e-6, 5e-7, -5e-7, 1e-300, -1e-300,
                             4.9e-324, -4.9e-324, 2.2250738585072014e-308,
                             -2.2250738585072014e-308, DMAX, -DMAX, 1e308,
                             0.1, 0.3, 1e15, 9007199254740992.0,
                             std::numeric_limits<double>::infinity(),
                             -std::numeric_limits<double>::infinity(),
                             std::numeric_limits<double>::quiet_NaN()};
  // eps() boundaries for AlmostEq / IsNegative.
  double e = eps();
  for (int k = -3; k <= 3; ++k) {
    pts.push_back(ulp_move(e, k));
    pts.push_back(ulp_move(-e, k));
    pts.push_back(ulp_move(1.0 + e, k));
  }
  for (double a : pts)
    for (double b : pts) Lim(a, b);
  // Near-equal pairs at k ULP, the regime the solver uses.
  for (int i = 0; i < 2000; ++i) {
    double a = std::pow(10.0, Uab(-12, 12)) * (U01() < 0.2 ? -1 : 1);
    Lim(a, ulp_move(a, Ui(-5, 5)));
  }
  // Random pairs of mixed magnitude and sign (raw bit patterns, finite).
  for (int i = 0; i < 2000; ++i) {
    double a, b;
    do { a = D(rng()); } while (!std::isfinite(a));
    do { b = D(rng()); } while (!std::isfinite(b));
    Lim(a, b);
  }
  for (int i = 0; i < 2000; ++i) {
    double a = Uab(-3e-6, 3e-6), b = a + Uab(-2e-6, 2e-6);
    Lim(a, b);
  }
}

// ----------------------------------------------------------------- graph ---
struct GNode { int kind; int grp; double qty; bool excl; std::string commod; int agent; };
struct GArc { int u, v; double pref; std::vector<double> ucaps, vcaps; };
struct GSpec {
  std::vector<double> rqty;
  std::vector<std::vector<double>> rcaps, scaps;
  std::vector<GNode> nodes;
  std::vector<GArc> arcs;
  std::map<std::string, double> weights;
};

static void PrintSpec(int id, const GSpec& s) {
  std::printf("graph %d\n", id);
  for (size_t i = 0; i < s.rqty.size(); ++i) {
    std::printf("rg %016" PRIx64 " %zu", B(s.rqty[i]), s.rcaps[i].size());
    for (double c : s.rcaps[i]) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
  }
  for (size_t i = 0; i < s.scaps.size(); ++i) {
    std::printf("sg %zu", s.scaps[i].size());
    for (double c : s.scaps[i]) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
  }
  for (const GNode& n : s.nodes)
    std::printf("node %c %d %016" PRIx64 " %d %s %d\n", n.kind ? 's' : 'r', n.grp,
                B(n.qty), n.excl ? 1 : 0, n.commod.c_str(), n.agent);
  for (const GArc& a : s.arcs) {
    std::printf("arc %d %d %016" PRIx64 " %zu", a.u, a.v, B(a.pref), a.ucaps.size());
    for (double c : a.ucaps) std::printf(" %016" PRIx64, B(c));
    std::printf(" %zu", a.vcaps.size());
    for (double c : a.vcaps) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
  }
  std::printf("weights %zu", s.weights.size());
  for (auto& kv : s.weights) std::printf(" %s %016" PRIx64, kv.first.c_str(), B(kv.second));
  std::printf("\n");
}

// cfg bit 0: exclusive_orders; bits 1-2: 0 none, 1 default, 2 END, 3 REVERSE.
static void SolveSpec(int id, const GSpec& s, int cfg) {
  ExchangeGraph g;
  std::vector<RequestGroup::Ptr> rgs;
  std::vector<ExchangeNodeGroup::Ptr> sgs;
  for (size_t i = 0; i < s.rqty.size(); ++i) {
    RequestGroup::Ptr r(new RequestGroup(s.rqty[i]));
    for (double c : s.rcaps[i]) r->AddCapacity(c);
    rgs.push_back(r);
    g.AddRequestGroup(r);
  }
  for (size_t i = 0; i < s.scaps.size(); ++i) {
    ExchangeNodeGroup::Ptr r(new ExchangeNodeGroup());
    for (double c : s.scaps[i]) r->AddCapacity(c);
    sgs.push_back(r);
    g.AddSupplyGroup(r);
  }
  std::vector<ExchangeNode::Ptr> nodes;
  std::map<ExchangeNode*, int> idx;
  for (const GNode& n : s.nodes) {
    ExchangeNode::Ptr p(new ExchangeNode(n.qty, n.excl, n.commod, n.agent));
    if (n.kind == 0) rgs[n.grp]->AddExchangeNode(p);
    else sgs[n.grp]->AddExchangeNode(p);
    idx[p.get()] = nodes.size();
    nodes.push_back(p);
  }
  for (const GArc& a : s.arcs) {
    Arc arc(nodes[a.u], nodes[a.v]);
    arc.pref(a.pref);
    nodes[a.u]->unit_capacities[arc] = a.ucaps;
    nodes[a.v]->unit_capacities[arc] = a.vcaps;
    nodes[a.u]->prefs[arc] = a.pref;
    g.AddArc(arc);
  }
  bool excl = cfg & 1;
  int ck = cfg >> 1;
  GreedyPreconditioner* c = NULL;
  if (ck == 1) c = new GreedyPreconditioner();
  if (ck == 2) c = new GreedyPreconditioner(s.weights, GreedyPreconditioner::END);
  if (ck == 3) c = new GreedyPreconditioner(s.weights, GreedyPreconditioner::REVERSE);
  GreedySolver solver(excl, c);
  // Address-order evidence: a request node's prefs map in iteration order,
  // printed only when it is not arc-insertion order (every spec adds a
  // request node's arcs in increasing bid-node index).
  for (size_t i = 0; i < nodes.size(); ++i) {
    if (nodes[i]->prefs.size() < 2) continue;
    std::vector<int> o;
    for (auto& kv : nodes[i]->prefs) o.push_back(idx[kv.first.vnode().get()]);
    bool sorted = true;
    for (size_t j = 1; j < o.size(); ++j) sorted = sorted && o[j - 1] < o[j];
    if (sorted) continue;
    std::printf("prefo %d %d %zu", id, cfg, i);
    for (int v : o) std::printf(" %d", v);
    std::printf("\n");
  }
  try {
    double obj = solver.Solve(&g);
    std::printf("res %d %d OK %016" PRIx64 "\n", id, cfg, B(obj));
  } catch (std::exception& e) {
    // The message, newlines flattened, follows for diagnosis.
    std::string msg = e.what();
    for (char& ch : msg)
      if (ch == '\n') ch = ' ';
    std::printf("res %d %d THROW %s\n", id, cfg, msg.c_str());
    return;
  }
  for (const Match& m : g.matches())
    std::printf("m %d %d %d %d %016" PRIx64 "\n", id, cfg, idx[m.first.unode().get()],
                idx[m.first.vnode().get()], B(m.second));
  std::printf("rgorder %d %d", id, cfg);
  for (auto& r : g.request_groups())
    for (size_t i = 0; i < rgs.size(); ++i)
      if (rgs[i] == r) std::printf(" %zu", i);
  std::printf("\n");
  for (size_t i = 0; i < rgs.size(); ++i) {
    std::printf("norder %d %d %zu", id, cfg, i);
    for (auto& n : rgs[i]->nodes()) std::printf(" %d", idx[n.get()]);
    std::printf("\n");
  }
}

static void RunSpec(int id, const GSpec& s) {
  PrintSpec(id, s);
  for (int cfg = 0; cfg < 8; ++cfg) SolveSpec(id, s, cfg);
}

static const char* COMMODS[] = {"a", "b", "c"};

static double RandQty() {
  double r = U01();
  if (r < 0.4) {
    static const double d[] = {1, 2, 2.5, 4, 5, 10};
    return d[Ui(0, 5)];
  }
  if (r < 0.45) return 0.0;
  return Uab(0.0, 20.0);
}
static double RandCap() {
  double r = U01();
  if (r < 0.15) return DMAX;
  if (r < 0.2) return 0.0;
  if (r < 0.5) {
    static const double d[] = {1, 3, 4, 7.5, 10, 30};
    return d[Ui(0, 5)];
  }
  return Uab(0.0, 30.0);
}
static double RandUnit() {
  double r = U01();
  if (r < 0.05) return 0.0;
  if (r < 0.5) {
    static const double d[] = {0.5, 1, 1, 2, 0.25};
    return d[Ui(0, 4)];
  }
  return Uab(0.05, 3.0);
}

static GSpec RandomSpec() {
  GSpec s;
  bool dyadic = U01() < 0.5;
  int nr = Ui(0, 4), ns = Ui(0, 4);
  for (int i = 0; i < nr; ++i) {
    s.rqty.push_back(U01() < 0.1 ? 0.0 : Uab(0.0, 40.0));
    if (U01() < 0.3) s.rqty.back() = std::floor(s.rqty.back());
    std::vector<double> c;
    int k = Ui(0, 2);
    for (int j = 0; j < k; ++j) c.push_back(RandCap());
    s.rcaps.push_back(c);
  }
  for (int i = 0; i < ns; ++i) {
    std::vector<double> c;
    int k = Ui(0, 3);
    for (int j = 0; j < k; ++j) c.push_back(RandCap());
    s.scaps.push_back(c);
  }
  std::vector<int> rn, sn;
  for (int i = 0; i < nr; ++i) {
    int k = Ui(0, 4);
    for (int j = 0; j < k; ++j) {
      rn.push_back(s.nodes.size());
      s.nodes.push_back(GNode{0, i, RandQty(), U01() < 0.3, COMMODS[Ui(0, 2)], Ui(-1, 3)});
    }
  }
  for (int i = 0; i < ns; ++i) {
    int k = Ui(0, 4);
    for (int j = 0; j < k; ++j) {
      sn.push_back(s.nodes.size());
      double q = RandQty();
      bool ex = U01() < 0.3;
      if (ex && !rn.empty() && U01() < 0.6)  // near-ULP copy of a request qty
        q = ulp_move(s.nodes[rn[Ui(0, rn.size() - 1)]].qty, Ui(-3, 3));
      s.nodes.push_back(GNode{1, i, q, ex, COMMODS[Ui(0, 2)], Ui(-1, 3)});
    }
  }
  double p_arc = Uab(0.2, 0.9);
  for (int u : rn)
    for (int v : sn) {
      if (U01() > p_arc) continue;
      GArc a;
      a.u = u;
      a.v = v;
      if (dyadic) {
        static const double d[] = {0.25, 0.5, 1, 2, 3};
        a.pref = d[Ui(0, 4)];
      } else {
        a.pref = Uab(0.1, 5.0);
      }
      for (size_t j = 0; j < s.rcaps[s.nodes[u].grp].size(); ++j) a.ucaps.push_back(RandUnit());
      for (size_t j = 0; j < s.scaps[s.nodes[v].grp].size(); ++j) a.vcaps.push_back(RandUnit());
      s.arcs.push_back(a);
    }
  static const char* WC[] = {"a", "b", "c", "d"};
  for (int i = 0; i < 4; ++i)
    if (U01() < 0.7) s.weights[WC[i]] = U01() < 0.3 ? double(Ui(0, 3)) : Uab(0.0, 5.0);
  return s;
}

// Hand-picked graphs. Helpers keep them readable.
static GSpec Two(double rq, std::vector<double> rcap, std::vector<double> scap) {
  GSpec s;
  s.rqty.push_back(rq);
  s.rcaps.push_back(rcap);
  s.scaps.push_back(scap);
  return s;
}
static int AddN(GSpec& s, int kind, double q, bool ex, int agent, const char* c = "a") {
  s.nodes.push_back(GNode{kind, 0, q, ex, c, agent});
  return s.nodes.size() - 1;
}
static void AddA(GSpec& s, int u, int v, double pref, std::vector<double> uc,
                 std::vector<double> vc) {
  s.arcs.push_back(GArc{u, v, pref, uc, vc});
}

static void GraphSection() {
  int id = 0;
  // H0 empty graph.
  RunSpec(id++, GSpec());
  // H1 request with no arcs at all.
  {
    GSpec s = Two(5, {}, {});
    AddN(s, 0, 5, false, 1);
    RunSpec(id++, s);
  }
  // H2 zero-target request group with arcs (loop runs at match == target).
  {
    GSpec s = Two(0, {}, {});
    int u = AddN(s, 0, 3, false, 1), v = AddN(s, 1, 3, false, 2);
    AddA(s, u, v, 1, {}, {});
    RunSpec(id++, s);
  }
  // H3 preference ties everywhere, same agent ids: pure stable-sort order.
  {
    GSpec s = Two(10, {}, {});
    int u1 = AddN(s, 0, 6, false, 1), u2 = AddN(s, 0, 6, false, 1);
    int v1 = AddN(s, 1, 4, false, 2), v2 = AddN(s, 1, 4, false, 2), v3 = AddN(s, 1, 4, false, 2);
    for (int u : {u1, u2})
      for (int v : {v1, v2, v3}) AddA(s, u, v, 1, {}, {});
    RunSpec(id++, s);
  }
  // H4 unlimited sentinel capacities on both sides.
  {
    GSpec s = Two(8, {DMAX}, {DMAX, 5});
    int u = AddN(s, 0, 8, false, 1), v = AddN(s, 1, 8, false, 2);
    AddA(s, u, v, 2, {1}, {1, 0.5});
    RunSpec(id++, s);
  }
  // H5 NaN capacity FIRST on a bid node: group cap 0, unit cap 0 -> 0/0.
  {
    GSpec s = Two(5, {}, {0.0, 10.0});
    int u = AddN(s, 0, 5, false, 1), v = AddN(s, 1, 3, false, 2);
    AddA(s, u, v, 1, {}, {0.0, 1.0});
    RunSpec(id++, s);
  }
  // H6 NaN capacity SECOND: min_element skips it on both sides.
  {
    GSpec s = Two(5, {}, {10.0, 0.0});
    int u = AddN(s, 0, 5, false, 1), v = AddN(s, 1, 3, false, 2);
    AddA(s, u, v, 1, {}, {1.0, 0.0});
    RunSpec(id++, s);
  }
  // H7 group capacity consumed to exactly 0, then a 0 unit capacity: NaN only cap.
  {
    GSpec s = Two(10, {}, {4.0});
    int u = AddN(s, 0, 10, false, 1);
    int v1 = AddN(s, 1, 4, false, 2), v2 = AddN(s, 1, 3, false, 2);
    AddA(s, u, v1, 2, {}, {1.0});
    AddA(s, u, v2, 1, {}, {0.0});
    RunSpec(id++, s);
  }
  // H8 NaN on a request node (max_element), first of two.
  {
    GSpec s = Two(10, {0.0, 6.0}, {});
    int u = AddN(s, 0, 10, false, 1), v = AddN(s, 1, 8, false, 2);
    AddA(s, u, v, 1, {0.0, 1.0}, {});
    RunSpec(id++, s);
  }
  // H9..H15 exclusive ULP boundaries, both / request-only / bid-only exclusive.
  for (int k = -3; k <= 3; ++k) {
    GSpec s = Two(4, {}, {});
    int u = AddN(s, 0, 4, true, 1);
    int v1 = AddN(s, 1, ulp_move(4, k), true, 2);
    int v2 = AddN(s, 1, ulp_move(4, k), false, 3);
    AddA(s, u, v1, 2, {}, {});
    AddA(s, u, v2, 1, {}, {});
    RunSpec(id++, s);
    GSpec t = Two(ulp_move(4, -k), {}, {});
    int w = AddN(t, 0, ulp_move(4, -k), false, 1);
    int x = AddN(t, 1, 4, true, 2);
    AddA(t, w, x, 1, {}, {});
    RunSpec(id++, t);
  }
  // Exclusive bid whose capacity-limited match falls short by 1..3 ULP.
  for (int k = 0; k <= 3; ++k) {
    GSpec s = Two(10, {}, {ulp_move(3, -k)});
    int u = AddN(s, 0, 10, false, 1), v = AddN(s, 1, 3, true, 2);
    AddA(s, u, v, 1, {}, {1});
    RunSpec(id++, s);
  }
  // Equal average preferences across request nodes, tie broken by agent id.
  {
    GSpec s = Two(5, {}, {});
    int u1 = AddN(s, 0, 5, false, 1), u2 = AddN(s, 0, 5, false, 3), u3 = AddN(s, 0, 5, false, -1);
    int v = AddN(s, 1, 4, false, 2);
    AddA(s, u1, v, 1, {}, {});
    AddA(s, u2, v, 1, {}, {});
    AddA(s, u3, v, 1, {}, {});
    RunSpec(id++, s);
  }
  // Over-match error: unit capacity < 1 lets the arc exceed the bid qty?
  // No: Capacity() caps at qty - curr. Upstream throws only via NaN (H5/H7).
  std::printf("hand_graphs %d\n", id);
  for (int i = 0; i < 1500; ++i) RunSpec(id++, RandomSpec());
  std::printf("graphs %d\n", id);
}

// ----------------------------------------------------------- translation ---
class Fac : public Facility {
 public:
  explicit Fac(Context* c) : Facility(c) {}
  virtual Agent* Clone() { return new Fac(context()); }
  virtual void InitInv(Inventories& inv) {}
  virtual Inventories SnapshotInv() { return Inventories(); }
  virtual void Tick() {}
  virtual void Tock() {}
  virtual std::string schema() { return ""; }
};

struct ScaledConv : public Converter<Product> {
  explicit ScaledConv(double c) : c(c) {}
  virtual double convert(Product::Ptr o, Arc const* a = NULL,
                         ExchangeTranslationContext<Product> const* ctx = NULL) const {
    return c * o->quantity();
  }
  double c;
};
struct ConstConv : public Converter<Product> {
  explicit ConstConv(double c) : c(c) {}
  virtual double convert(Product::Ptr o, Arc const* a = NULL,
                         ExchangeTranslationContext<Product> const* ctx = NULL) const {
    return c;
  }
  double c;
};

static CapacityConstraint<Product> MakeCon(double cap, int kind, double c) {
  if (kind == 1) return CapacityConstraint<Product>(cap, Converter<Product>::Ptr(new ScaledConv(c)));
  if (kind == 2) return CapacityConstraint<Product>(cap, Converter<Product>::Ptr(new ConstConv(c)));
  return CapacityConstraint<Product>(cap);
}

static std::vector<Fac*> agents;

struct TReq { double qty; std::string commod; double pref; bool excl; };
struct TCon { double cap; int kind; double c; };
struct TBid { int rp, ri; double qty; bool excl; double pref; };
struct TSpec {
  std::vector<int> ragent, bagent;
  std::vector<std::vector<TReq>> reqs;
  std::vector<std::vector<int>> mutual;
  std::vector<std::vector<TCon>> rcons, bcons;
  std::vector<std::vector<TBid>> bids;
  bool scramble = false;  // free same-sized blocks first (glibc tcache LIFO)
};

static void RunT(int id, const TSpec& s) {
  std::printf("tcase %d\n", id);
  ExchangeContext<Product> ctx;
  std::vector<RequestPortfolio<Product>::Ptr> rps;
  std::map<Request<Product>*, std::pair<int, int>> rid;
  std::vector<std::vector<Request<Product>*>> rptr;
  for (size_t p = 0; p < s.reqs.size(); ++p) {
    RequestPortfolio<Product>::Ptr rp(new RequestPortfolio<Product>());
    Fac* a = agents[s.ragent[p]];
    std::printf("rp %zu %d\n", p, a->id());
    rptr.push_back({});
    for (size_t i = 0; i < s.reqs[p].size(); ++i) {
      const TReq& r = s.reqs[p][i];
      Request<Product>* q = rp->AddRequest(Product::CreateUntracked(r.qty, "q"), a,
                                           r.commod, r.pref, r.excl);
      rid[q] = std::make_pair((int)p, (int)i);
      rptr.back().push_back(q);
      std::printf("req %zu %zu %016" PRIx64 " %s %016" PRIx64 " %d\n", p, i, B(r.qty),
                  r.commod.c_str(), B(r.pref), r.excl ? 1 : 0);
    }
    if (!s.mutual[p].empty()) {
      std::vector<Request<Product>*> m;
      std::printf("mutual %zu", p);
      for (int i : s.mutual[p]) {
        m.push_back(rptr.back()[i]);
        std::printf(" %d", i);
      }
      std::printf("\n");
      rp->AddMutualReqs(m);
    }
    for (const TCon& c : s.rcons[p]) {
      rp->AddConstraint(MakeCon(c.cap, c.kind, c.c));
      std::printf("rcon %zu %016" PRIx64 " %d %016" PRIx64 "\n", p, B(c.cap), c.kind, B(c.c));
    }
    std::printf("rpqty %zu %016" PRIx64 "\n", p, B(rp->qty()));
    rps.push_back(rp);
  }
  std::vector<BidPortfolio<Product>::Ptr> bps;
  std::map<Bid<Product>*, std::pair<int, int>> bid_id;
  for (size_t q = 0; q < s.bids.size(); ++q) {
    BidPortfolio<Product>::Ptr bp(new BidPortfolio<Product>());
    Fac* a = agents[s.bagent[q]];
    std::printf("bp %zu %d\n", q, a->id());
    if (s.scramble) {
      std::vector<void*> blk;
      for (size_t j = 0; j < s.bids[q].size(); ++j) blk.push_back(::operator new(sizeof(Bid<Product>)));
      for (void* b : blk) ::operator delete(b);
    }
    for (size_t j = 0; j < s.bids[q].size(); ++j) {
      const TBid& b = s.bids[q][j];
      Bid<Product>* x = bp->AddBid(rptr[b.rp][b.ri], Product::CreateUntracked(b.qty, "q"), a,
                                   b.excl, b.pref);
      bid_id[x] = std::make_pair((int)q, (int)j);
      std::printf("bid %zu %zu %d %d %016" PRIx64 " %d %016" PRIx64 "\n", q, j, b.rp, b.ri,
                  B(b.qty), b.excl ? 1 : 0, B(b.pref));
    }
    for (const TCon& c : s.bcons[q]) {
      bp->AddConstraint(MakeCon(c.cap, c.kind, c.c));
      std::printf("bcon %zu %016" PRIx64 " %d %016" PRIx64 "\n", q, B(c.cap), c.kind, B(c.c));
    }
    std::printf("bidorder %zu", q);
    for (Bid<Product>* x : bp->bids()) std::printf(" %d", bid_id[x].second);
    std::printf("\n");
    bps.push_back(bp);
  }
  for (auto& rp : rps) ctx.AddRequestPortfolio(rp);
  for (auto& bp : bps) ctx.AddBidPortfolio(bp);

  ExchangeTranslator<Product> xlator(&ctx);
  ExchangeGraph::Ptr g;
  try {
    g = xlator.Translate();
  } catch (std::exception& e) {
    std::printf("tg THROW\n");
    return;
  }
  std::map<ExchangeNode*, int> idx;
  int n = 0;
  for (auto& r : g->request_groups()) {
    std::printf("tg_rg %016" PRIx64 " %zu", B(r->qty()), r->capacities().size());
    for (double c : r->capacities()) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
    for (auto& x : r->nodes()) {
      idx[x.get()] = n++;
      std::printf("tg_node %016" PRIx64 " %d %s %d\n", B(x->qty), x->exclusive ? 1 : 0,
                  x->commod.c_str(), x->agent_id);
    }
  }
  for (auto& r : g->supply_groups()) {
    std::printf("tg_sg %zu", r->capacities().size());
    for (double c : r->capacities()) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
    for (auto& x : r->nodes()) {
      idx[x.get()] = n++;
      std::printf("tg_node %016" PRIx64 " %d %s %d\n", B(x->qty), x->exclusive ? 1 : 0,
                  x->commod.c_str(), x->agent_id);
    }
  }
  for (const Arc& a : g->arcs()) {
    ExchangeNode::Ptr u = a.unode(), v = a.vnode();
    std::printf("tg_arc %d %d %016" PRIx64 " %d %016" PRIx64 " %016" PRIx64, idx[u.get()],
                idx[v.get()], B(a.pref()), a.exclusive() ? 1 : 0, B(a.excl_val()),
                B(u->prefs[a]));
    std::vector<double>& uc = u->unit_capacities[a];
    std::vector<double>& vc = v->unit_capacities[a];
    std::printf(" %zu", uc.size());
    for (double c : uc) std::printf(" %016" PRIx64, B(c));
    std::printf(" %zu", vc.size());
    for (double c : vc) std::printf(" %016" PRIx64, B(c));
    std::printf("\n");
  }
  GreedySolver solver;
  double obj;
  try {
    obj = solver.Solve(g.get());
  } catch (std::exception& e) {
    std::printf("tr THROW\n");
    return;
  }
  std::vector<Trade<Product>> trades;
  xlator.BackTranslateSolution(g->matches(), trades);
  for (auto& t : trades) {
    std::pair<int, int> r = rid[t.request], b = bid_id[t.bid];
    std::printf("tr_trade %d %d %d %d %016" PRIx64 "\n", r.first, r.second, b.first, b.second,
                B(t.amt));
  }
  std::printf("tr_obj %016" PRIx64 "\n", B(obj));
}

static double RandPref(bool dyadic) {
  if (dyadic) {
    static const double d[] = {0.5, 1, 2, 3};
    return d[Ui(0, 3)];
  }
  return Uab(0.1, 5.0);
}
static TCon RandCon() {
  TCon c;
  c.cap = U01() < 0.3 ? double(Ui(1, 20)) : Uab(0.5, 40.0);
  c.kind = Ui(0, 2);
  c.c = c.kind == 1 ? (U01() < 0.5 ? 0.5 * Ui(1, 6) : Uab(0.1, 3.0))
                    : (c.kind == 2 ? Uab(0.5, 10.0) : 0.0);
  return c;
}

static TSpec RandomT() {
  TSpec s;
  bool dy = U01() < 0.5;
  int np = Ui(1, 3);
  for (int p = 0; p < np; ++p) {
    s.ragent.push_back(Ui(0, agents.size() - 1));
    std::vector<TReq> rs;
    int k = Ui(1, 4);
    for (int i = 0; i < k; ++i) {
      double q = U01() < 0.4 ? double(Ui(1, 10)) : Uab(0.1, 20.0);
      rs.push_back(TReq{q, U01() < 0.5 ? "a" : "b", RandPref(dy), U01() < 0.25});
    }
    s.reqs.push_back(rs);
    std::vector<int> m;
    if (k >= 2 && U01() < 0.35) {
      for (int i = 0; i < k; ++i)
        if (U01() < 0.7) m.push_back(i);
      if (m.size() < 2) m.clear();
    }
    s.mutual.push_back(m);
    std::vector<TCon> cs;
    int nc = Ui(0, 2);
    for (int i = 0; i < nc; ++i) cs.push_back(RandCon());
    s.rcons.push_back(cs);
  }
  int nb = Ui(1, 3);
  for (int q = 0; q < nb; ++q) {
    s.bagent.push_back(Ui(0, agents.size() - 1));
    std::vector<TBid> bs;
    int k = Ui(1, 5);
    for (int j = 0; j < k; ++j) {
      TBid b;
      b.rp = Ui(0, np - 1);
      b.ri = Ui(0, s.reqs[b.rp].size() - 1);
      double rq = s.reqs[b.rp][b.ri].qty;
      double r = U01();
      b.qty = r < 0.3 ? rq : (r < 0.45 ? ulp_move(rq, Ui(-3, 3)) : Uab(0.1, 20.0));
      b.excl = U01() < 0.3;
      b.pref = U01() < 0.5 ? std::numeric_limits<double>::quiet_NaN() : RandPref(dy);
      bs.push_back(b);
    }
    s.bids.push_back(bs);
    std::vector<TCon> cs;
    int nc = Ui(0, 2);
    for (int i = 0; i < nc; ++i) cs.push_back(RandCon());
    s.bcons.push_back(cs);
  }
  return s;
}

static void TranslationSection() {
  int id = 0;
  // T0: address-order demonstration. One request for 10, one bidder with two
  // non-exclusive bids of 6 at equal preference: the stable-sort tie between
  // the two arcs is resolved by arc creation order = std::set<Bid*> order.
  for (int scramble = 0; scramble <= 1; ++scramble) {
    TSpec s;
    s.ragent = {0};
    s.reqs = {{TReq{10, "a", 1, false}}};
    s.mutual = {{}};
    s.rcons = {{}};
    s.bagent = {1};
    double nan = std::numeric_limits<double>::quiet_NaN();
    s.bids = {{TBid{0, 0, 6, false, nan}, TBid{0, 0, 6, false, nan}, TBid{0, 0, 6, false, nan}}};
    s.bcons = {{}};
    s.scramble = scramble;
    RunT(id++, s);
  }
  std::printf("hand_trans %d\n", id);
  for (int i = 0; i < 1000; ++i) {
    TSpec s = RandomT();
    s.scramble = (i % 10 == 9);
    RunT(id++, s);
  }
  std::printf("trans %d\n", id);
}

int main() {
  std::printf("seed %016" PRIx64 "\n", SEED);
  LimitsSection();
  GraphSection();
  Timer ti;
  Recorder rec;
  Context* ctx = new Context(&ti, &rec);
  for (int i = 0; i < 4; ++i) agents.push_back(new Fac(ctx));
  TranslationSection();
  std::printf("end\n");
  return 0;
}
