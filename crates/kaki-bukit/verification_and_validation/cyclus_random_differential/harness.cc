// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Theodore Ong and the outram-park contributors.
//
// Differential harness for CYCLUS's RandomNumberGenerator (gh:#2016), linked
// against libcyclus built at the pinned d4faab7 (Release, -O3 -DNDEBUG,
// Boost 1.85.0 headers). It calls cyclus's own routines unmodified:
// RandomNumberGenerator::Initialize / random / random_01 /
// random_uniform_int / random_uniform_real / random_normal_real /
// random_normal_int / makeNormalDist and every distribution wrapper's
// sample(). Three wrappers (PoissonDoubleDist, ExponentialDoubleDist,
// BinaryDoubleDist) are abstract in upstream (no max() override) and cannot
// be constructed; for them, and for the Poisson wrappers whose boost member
// is built from an uninitialised field, the boost distribution the wrapper
// holds is called directly on cyclus's generator `gen_` (reached through
// the `::RandomTest` friend declaration in random_number_generator.h).
//
// Output (stdout), one record per line:
//   T <table> <index> <bits>               Boost tables, as the headers give them
//   B <kind> <seed> <p1> <p2> <p3> <p4>    a block: generator re-seeded with
//                                          <seed> (decimal uint64), params as
//                                          16-hex-digit double bits
//   V <v> <v> ...                          the block's draws: doubles as
//                                          16 hex digits of bits, ints decimal
//   M <seed> <n>                           interleaved block on one stream
//   O <op> <v>                             one interleaved draw
//   P <bits>                               PoissonIntDist::mean() after
//                                          placement-new over 3.0 bytes
#include <cstdio>
#include <cstdint>
#include <cstring>
#include <limits>
#include <new>
#include <random>
#include <vector>

#include "context.h"
#include "random_number_generator.h"

class RandomTest {
 public:
  static cyclus::Generator& gen() { return cyclus::RandomNumberGenerator::gen_; }
};

using cyclus::RandomNumberGenerator;

static uint64_t bits(double x) {
  uint64_t b;
  std::memcpy(&b, &x, 8);
  return b;
}

static RandomNumberGenerator rng;
static const int N = 400;

static void reseed(uint64_t seed) {
  cyclus::SimInfo si;
  si.seed = seed;
  rng.Initialize(si);
}

static void head(const char* kind, uint64_t seed, double a, double b, double c,
                 double d) {
  std::printf("B %s %llu %016llx %016llx %016llx %016llx\n", kind,
              (unsigned long long)seed, (unsigned long long)bits(a),
              (unsigned long long)bits(b), (unsigned long long)bits(c),
              (unsigned long long)bits(d));
}

template <class F>
static void dblock(const char* kind, uint64_t seed, double a, double b,
                   double c, double d, int n, F f) {
  head(kind, seed, a, b, c, d);
  reseed(seed);
  std::printf("V");
  for (int i = 0; i < n; ++i)
    std::printf(" %016llx", (unsigned long long)bits(f()));
  std::printf("\n");
}

template <class F>
static void iblock(const char* kind, uint64_t seed, double a, double b,
                   double c, double d, int n, F f) {
  head(kind, seed, a, b, c, d);
  reseed(seed);
  std::printf("V");
  for (int i = 0; i < n; ++i) std::printf(" %lld", (long long)f());
  std::printf("\n");
}

static void tables() {
  using boost::random::detail::normal_table;
  using boost::random::detail::exponential_table;
  for (int i = 0; i < 129; ++i)
    std::printf("T NORMAL_X %d %016llx\n", i,
                (unsigned long long)bits(normal_table<double>::table_x[i]));
  for (int i = 0; i < 129; ++i)
    std::printf("T NORMAL_Y %d %016llx\n", i,
                (unsigned long long)bits(normal_table<double>::table_y[i]));
  for (int i = 0; i < 257; ++i)
    std::printf("T EXP_X %d %016llx\n", i,
                (unsigned long long)bits(exponential_table<double>::table_x[i]));
  for (int i = 0; i < 257; ++i)
    std::printf("T EXP_Y %d %016llx\n", i,
                (unsigned long long)bits(exponential_table<double>::table_y[i]));
  for (int i = 0; i < 10; ++i)
    std::printf("T POISSON_LOG_FACTORIAL %d %016llx\n", i,
                (unsigned long long)bits(
                    boost::random::detail::poisson_table<double>::value[i]));
  for (int i = 0; i < 10; ++i)
    std::printf("T BINOMIAL_FC %d %016llx\n", i,
                (unsigned long long)bits(
                    boost::random::detail::binomial_table<double>::table[i]));
}

int main() {
  const double DMAX = std::numeric_limits<double>::max();
  const int IMAX = std::numeric_limits<int>::max();
  const int IMIN = std::numeric_limits<int>::min();
  tables();

  // Seeds: the default, a small one, 0, 2^32-1, a 64-bit value (the
  // generator takes uint32), and a negative deck seed as xml_file_loader
  // stores it (int -> uint64_t).
  const uint64_t raw_seeds[] = {20160212ull, 1ull, 0ull, 4294967295ull,
                                0x100000007ull, (uint64_t)(int64_t)-5};
  for (uint64_t s : raw_seeds)
    iblock("raw", s, 0, 0, 0, 0, 2000,
           [] { return (long long)(uint32_t)rng.random(); });

  const uint64_t seeds[] = {20160212ull, 42ull, (uint64_t)(int64_t)-5};
  for (uint64_t s : seeds) {
    dblock("u01", s, 0, 0, 0, 0, N, [] { return rng.random_01(); });

    const int ui[][2] = {{0, 1},     {1, 6},     {-100, 100}, {IMIN, IMAX},
                         {5, 5},     {0, IMAX},  {-7, 1000000}};
    for (auto& p : ui)
      iblock("uint", s, p[0], p[1], 0, 0, N,
             [&] { return rng.random_uniform_int(p[0], p[1]); });

    const double ur[][2] = {{0, 1}, {0.2, 0.9}, {-3.5, 1e6}, {-1e308, 1e308},
                            {1e-300, 2e-300}};
    for (auto& p : ur)
      dblock("ureal", s, p[0], p[1], 0, 0, N,
             [&] { return rng.random_uniform_real(p[0], p[1]); });

    const double nr[][4] = {{0, 1, 0, DMAX},
                            {10, 3, -1e300, 1e300},
                            {0.5, 0.2, 0, 1},
                            {-2, 5, -3, 3}};
    for (auto& p : nr)
      dblock("nreal", s, p[0], p[1], p[2], p[3], N,
             [&] { return rng.random_normal_real(p[0], p[1], p[2], p[3]); });

    const double ni[][4] = {{3, 1, 0, (double)IMAX}, {100, 30, 0, (double)IMAX},
                            {0.5, 2, -3, 3}, {2.5, 0.5, 0, 10}};
    for (auto& p : ni)
      iblock("nint", s, p[0], p[1], p[2], p[3], N, [&] {
        return rng.random_normal_int(p[0], p[1], (int)p[2], (int)p[3]);
      });

    const double mk[][2] = {{0, 1}, {5, 0.25}, {-1e3, 40}};
    for (auto& p : mk) {
      head("mknorm", s, p[0], p[1], 0, 0);
      reseed(s);
      cyclus::NormalDist d = RandomNumberGenerator::makeNormalDist(p[0], p[1], 0, 0);
      std::printf("V");
      for (int i = 0; i < N; ++i)
        std::printf(" %016llx", (unsigned long long)bits(d()));
      std::printf("\n");
    }

    dblock("d_fixed", s, 0.75, 0, 0, 0, 3, [] {
      cyclus::FixedDoubleDist d(0.75);
      return d.sample();
    });

    const double du[][2] = {{0, 1}, {0.1, 1.0}, {-5, 5}};
    for (auto& p : du) {
      cyclus::UniformDoubleDist d(p[0], p[1]);
      dblock("d_uniform", s, p[0], p[1], 0, 0, N, [&] { return d.sample(); });
    }

    const double dn[][4] = {{0.5, 0.2, 0, 1}, {0.6, 0.3, 0.3, 0.8},
                            {0, 1, -10, 10},  {3.0, 1.0, 3.5, 3.6}};
    for (auto& p : dn) {
      cyclus::NormalDoubleDist d(p[0], p[1], p[2], p[3]);
      dblock("d_normal", s, p[0], p[1], p[2], p[3], N, [&] { return d.sample(); });
    }

    const double pm[] = {0.5, 3, 9.99, 10, 25.5, 1000};
    for (double m : pm) {
      boost::random::poisson_distribution<> d(m);
      dblock("d_poisson", s, m, 0, 0, 0, N,
             [&] { return (double)d(RandomTest::gen()); });
      iblock("i_poisson", s, m, 0, 0, 0, N,
             [&] { return d(RandomTest::gen()); });
    }

    const double el[] = {1, 0.25, 3.4426198558966521214};
    for (double l : el) {
      boost::random::exponential_distribution<> d(l);
      dblock("d_exp", s, l, 0, 0, 0, N, [&] { return d(RandomTest::gen()); });
      cyclus::ExponentialIntDist di(l);
      iblock("i_exp", s, l, 0, 0, 0, N, [&] { return di.sample(); });
    }

    const double db[][3] = {{0.3, 1.5, -2.5}, {0.5, 7, 8}, {0.9, 0.25, 4}};
    for (auto& p : db) {
      boost::random::binomial_distribution<int> d(1, p[0]);
      dblock("d_binary", s, p[0], p[1], p[2], 0, N,
             [&] { return d(RandomTest::gen()) ? p[1] : p[2]; });
    }

    iblock("i_fixed", s, 4, 0, 0, 0, 3, [] {
      cyclus::FixedIntDist d(4);
      return d.sample();
    });

    const int iu[][2] = {{1, 4}, {0, 3}, {-10, 10}};
    for (auto& p : iu) {
      cyclus::UniformIntDist d(p[0], p[1]);
      iblock("i_uniform", s, p[0], p[1], 0, 0, N, [&] { return d.sample(); });
    }

    const double in[][4] = {{3, 1, 1, (double)IMAX}, {2, 1.5, 1, (double)IMAX},
                            {50, 10, 0, 100}};
    for (auto& p : in) {
      cyclus::NormalIntDist d(p[0], p[1], (int)p[2], (int)p[3]);
      iblock("i_normal", s, p[0], p[1], p[2], p[3], N, [&] { return d.sample(); });
    }

    const double ib[][2] = {{1, 0.3}, {10, 0.5}, {20, 0.7}, {100, 0.4},
                            {1000, 0.05}, {50, 0.99}, {500, 0.5}};
    for (auto& p : ib) {
      cyclus::BinomialIntDist d((int)p[0], p[1]);
      iblock("i_binomial", s, p[0], p[1], 0, 0, N, [&] { return d.sample(); });
    }

    const double nb[][2] = {{1, 0.3}, {1, 0.5}, {1, 0.05}, {3, 0.4},
                            {10, 0.2}, {1, 1.0}};
    for (auto& p : nb) {
      cyclus::NegativeBinomialIntDist d((int)p[0], p[1]);
      iblock("i_negbin", s, p[0], p[1], 0, 0, N, [&] { return d.sample(); });
    }

    const double bi[][3] = {{0.4, 1, 4}, {0.7, 5, 1}, {0.0, 3, 2}};
    for (auto& p : bi) {
      cyclus::BinaryIntDist d(p[0], (int)p[1], (int)p[2]);
      iblock("i_binary", s, p[0], p[1], p[2], 0, N, [&] { return d.sample(); });
    }
  }

  // Interleaved: one stream, ops in an order drawn from a fixed-seed
  // std::mt19937_64, so state carried across distributions is compared too.
  {
    std::mt19937_64 order(2016);
    const int NOPS = 4000;
    cyclus::UniformDoubleDist du(0.1, 0.9);
    cyclus::NormalDoubleDist dn(0.5, 0.2, 0, 1);
    cyclus::UniformIntDist iu(1, 5);
    cyclus::NormalIntDist in(3, 1, 1, IMAX);
    cyclus::BinomialIntDist ib(100, 0.4);
    cyclus::NegativeBinomialIntDist inb(1, 0.3);
    cyclus::BinaryIntDist ibi(0.4, 1, 4);
    cyclus::ExponentialIntDist ie(0.2);
    boost::random::poisson_distribution<> dp(25.5);
    std::printf("M 20160212 %d\n", NOPS);
    reseed(20160212ull);
    for (int k = 0; k < NOPS; ++k) {
      int op = (int)(order() % 12);
      switch (op) {
        case 0: std::printf("O 0 %u\n", (uint32_t)rng.random()); break;
        case 1: std::printf("O 1 %016llx\n", (unsigned long long)bits(rng.random_01())); break;
        case 2: std::printf("O 2 %d\n", rng.random_uniform_int(-3, 9)); break;
        case 3: std::printf("O 3 %016llx\n", (unsigned long long)bits(rng.random_normal_real(1, 2, -1, 4))); break;
        case 4: std::printf("O 4 %016llx\n", (unsigned long long)bits(du.sample())); break;
        case 5: std::printf("O 5 %016llx\n", (unsigned long long)bits(dn.sample())); break;
        case 6: std::printf("O 6 %d\n", iu.sample()); break;
        case 7: std::printf("O 7 %d\n", in.sample()); break;
        case 8: std::printf("O 8 %d\n", ib.sample()); break;
        case 9: std::printf("O 9 %d\n", inb.sample()); break;
        case 10: std::printf("O 10 %d\n", ibi.sample()); break;
        default: {
          // Two statements: argument evaluation order is unspecified.
          int a = ie.sample();
          int b = dp(RandomTest::gen());
          std::printf("O 11 %d %d\n", a, b);
          break;
        }
      }
    }
  }

  // PoissonIntDist(mean) builds its boost member from the uninitialised
  // field mean_ (dist(mean_), not dist(mean)). Placement-new over a buffer
  // whose bytes are 3.0 shows the distribution takes whatever was there.
  {
    alignas(cyclus::PoissonIntDist) unsigned char buf[sizeof(cyclus::PoissonIntDist)];
    double three = 3.0;
    for (size_t o = 0; o + 8 <= sizeof(buf); o += 8) std::memcpy(buf + o, &three, 8);
    cyclus::PoissonIntDist* p = new (buf) cyclus::PoissonIntDist(7.0);
    std::printf("P %016llx\n", (unsigned long long)bits(p->mean()));
    reseed(20160212ull);
    head("i_poisson_ub", 20160212ull, 7.0, 0, 0, 0);
    std::printf("V");
    for (int i = 0; i < N; ++i) std::printf(" %d", p->sample());
    std::printf("\n");
  }
  return 0;
}
