// Dump probe for gh:#1363 (ESI pimpleFoam cavity bit-parity). Writes
// dump/<step>_<corr>_<name> with one %.17g value per line (vectors x y z).
#include <cstdio>
#include <cstdlib>
static int dumpStep = 0;
static int dumpCorr = 0;
static bool dumpOn()
{
    const char* e = std::getenv("DUMP_STEPS");
    return dumpStep <= (e ? std::atoi(e) : 1);
}
static std::FILE* dumpOpen(const Foam::word& name)
{
    Foam::mkDir("dump");
    char fn[512];
    std::snprintf(fn, sizeof fn, "dump/%d_%d_%s", dumpStep, dumpCorr, name.c_str());
    return std::fopen(fn, "w");
}
static void dump(const Foam::word& name, const Foam::scalarField& f)
{
    if (!dumpOn()) return;
    std::FILE* fp = dumpOpen(name);
    forAll(f, i) std::fprintf(fp, "%.17g\n", f[i]);
    std::fclose(fp);
}
static void dump(const Foam::word& name, const Foam::vectorField& f)
{
    if (!dumpOn()) return;
    std::FILE* fp = dumpOpen(name);
    forAll(f, i) std::fprintf(fp, "%.17g %.17g %.17g\n", f[i].x(), f[i].y(), f[i].z());
    std::fclose(fp);
}
