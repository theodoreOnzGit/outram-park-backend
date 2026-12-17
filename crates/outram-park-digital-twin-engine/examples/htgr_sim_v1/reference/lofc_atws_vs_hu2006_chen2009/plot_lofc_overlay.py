# SPDX-License-Identifier: AGPL-3.0-only
# Overlay of htgr_sim_v1's LOFC / ATWS DLOFC runs against the measured HTR-10
# 2003 LOFC ATWS power ([H06] Fig 3, [C09] Figs 4 and 6). A plotting script
# for the record `../lofc_atws_vs_hu2006_chen2009.md`; it computes nothing
# that the record does not tabulate. Uncalibrated comparison, not validation.
#
# Usage (matplotlib, run isolated):
#   python3 -I plot_lofc_overlay.py <repo root> <this folder>
# Reads the decimated model traces committed beside it (traces_*.csv, written
# by `decimate` from the live trend logs) and the measured CSVs in
# docs/reactor-scoping/htr10-th-data/.
import csv
import os
import sys

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt  # noqa: E402

TRIP_S = 600.0
TRACE_COLS = ["sim_time_s", "fission_mw", "decay_heat_mw", "rccs_mw", "peak_kernel_k", "centre_fuel_k",
              "bed_k", "core_inlet_k", "core_outlet_k", "primary_pressure_mpa", "primary_helium_kg",
              "bed_upflow_kg_s"]
# Categorical slots 1-3 of the dataviz reference palette, in fixed order.
MODEL = [("rz_lofc", "model R-Z, pressurised LOFC (--lofc-at)", "#257de0", "-"),
         ("on_lofc", "model one-node ablation, LOFC", "#f47230", "--"),
         ("rz_dlofc", "model R-Z, ATWS DLOFC (--dlofc-at)", "#00b894", "-.")]
INK, INK2, GRID = "#191919", "#666666", "#e6e6e6"


# A digitised column whose half-width exceeds this spans two features of the
# figure (in [C09] Fig 4, 220-256 s: the curve and something near the top of
# the frame, half-width ~0.47), so its centre is not a reading. Dropped from
# the plot, and said so in the record.
MAX_HALFWIDTH = 0.3
# The same span of [C09] Fig 4 also holds one narrow column at 253.87 s reading
# 0.975 between neighbours at ~0.02-0.04: part of the same contamination. The
# whole span 218-258 s of that file is left out of the plot.
C09_FIG4_CONTAMINATED_S = (218.0, 258.0)


def measured(path, ycol):
    rows = []
    with open(path) as f:
        for line in f:
            if line.startswith("#") or line.startswith("t_s") or not line.strip():
                continue
            v = line.strip().split(",")
            if float(v[-1]) > MAX_HALFWIDTH:
                continue
            rows.append((float(v[0]), float(v[ycol])))
    return rows


def decimate(log_path, out_path, every_s=5.0):
    """Keep one row every `every_s` of plant time, the trip neighbourhood at 1 s."""
    with open(log_path) as f, open(out_path, "w", newline="") as g:
        r = csv.DictReader(f)
        w = csv.writer(g)
        w.writerow(TRACE_COLS)
        last = -1e9
        for row in r:
            t = float(row["sim_time_s"])
            dense = TRIP_S - 5.0 <= t <= TRIP_S + 600.0
            if dense or t - last >= every_s:
                last = t
                w.writerow([row[c] for c in TRACE_COLS])


def trace(path):
    with open(path) as f:
        rows = list(csv.DictReader(f))
    t = [float(r["sim_time_s"]) for r in rows]
    pre = [float(r["fission_mw"]) for r, tt in zip(rows, t) if tt <= TRIP_S]
    p0 = pre[-1]
    out = {c: [float(r[c]) for r in rows] for c in TRACE_COLS}
    out["t_after"] = [tt - TRIP_S for tt in t]
    out["rel"] = [p / p0 for p in out["fission_mw"]]
    out["p0"] = p0
    return out


def style(ax, xlabel, ylabel):
    ax.grid(True, color=GRID, linewidth=0.8)
    ax.set_axisbelow(True)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    for s in ("left", "bottom"):
        ax.spines[s].set_color(INK2)
    ax.tick_params(colors=INK2)
    ax.set_xlabel(xlabel, color=INK)
    ax.set_ylabel(ylabel, color=INK)


def main():
    root, here = sys.argv[1], sys.argv[2]
    data = os.path.join(root, "docs/reactor-scoping/htr10-th-data")
    h06 = measured(os.path.join(data, "lofc-power-short-h06-fig3.csv"), 1)
    c09s = [(t, p) for t, p in measured(os.path.join(data, "lofc-power-short-c09-fig4.csv"), 1)
            if not C09_FIG4_CONTAMINATED_S[0] <= t <= C09_FIG4_CONTAMINATED_S[1]]
    c09l = measured(os.path.join(data, "lofc-power-long-c09-fig6.csv"), 1)
    runs = {}
    for key, *_ in MODEL:
        p = os.path.join(here, f"traces_{key}.csv")
        if os.path.exists(p):
            runs[key] = trace(p)

    def model_lines(ax, xmax):
        for key, label, colour, ls in MODEL:
            if key in runs:
                r = runs[key]
                xs = [x for x in r["t_after"] if -20 <= x <= xmax]
                ys = [y for x, y in zip(r["t_after"], r["rel"]) if -20 <= x <= xmax]
                ax.plot(xs, ys, color=colour, linestyle=ls, linewidth=2, label=f"{label}, P0 {r['p0']:.2f} MW")

    # Figure 1: short term, linear and log.
    fig, axes = plt.subplots(1, 2, figsize=(12, 4.6), dpi=130)
    for ax, log in zip(axes, (False, True)):
        ax.plot([t for t, _ in h06], [p for _, p in h06], color=INK, linewidth=2.5, label="measured [H06] Fig 3")
        ax.plot([t for t, _ in c09s], [p for _, p in c09s], "o", color=INK2, markersize=3,
                markerfacecolor="white", label="measured [C09] Fig 4")
        model_lines(ax, 500)
        ax.set_xlim(-20, 500)
        if log:
            ax.set_yscale("log")
            ax.set_ylim(1e-3, 1.3)
        else:
            ax.set_ylim(0, 1.1)
        style(ax, "time after the circulator trip, s", "fission power / pre-trip")
    axes[0].legend(frameon=False, fontsize=8, loc="upper right")
    fig.suptitle("HTR-10 LOFC without scram, first 500 s: htgr_sim_v1 (uncalibrated) against the 2003 test",
                 color=INK, fontsize=11)
    fig.tight_layout()
    fig.savefig(os.path.join(here, "power_short_0_500s.png"))
    plt.close(fig)

    # Figure 2: long term, log.
    fig, ax = plt.subplots(figsize=(12, 5), dpi=130)
    ax.plot([t for t, _ in c09l], [p for _, p in c09l], color=INK, linewidth=2.5, label="measured [C09] Fig 6")
    model_lines(ax, 10800)
    ax.set_yscale("log")
    ax.set_ylim(1e-6, 1.5)
    ax.set_xlim(-100, 10800)
    style(ax, "time after the circulator trip (LOFC) or the rupture (DLOFC), s", "fission power / pre-trip")
    ax.legend(frameon=False, fontsize=8, loc="upper right")
    ax.set_title("HTR-10 LOFC without scram, 0-3 h: re-criticality and long-term power (uncalibrated)",
                 color=INK, fontsize=11)
    fig.tight_layout()
    fig.savefig(os.path.join(here, "power_long_0_3h.png"))
    plt.close(fig)

    # Figure 3: long term, linear (the peaks' sizes).
    fig, ax = plt.subplots(figsize=(12, 4.6), dpi=130)
    ax.plot([t for t, _ in c09l], [p for _, p in c09l], color=INK, linewidth=2.5, label="measured [C09] Fig 6")
    model_lines(ax, 10800)
    ax.set_ylim(0, 0.35)
    ax.set_xlim(-100, 10800)
    style(ax, "time after the trip / rupture, s", "fission power / pre-trip")
    ax.legend(frameon=False, fontsize=8, loc="upper right")
    ax.set_title("Same, linear scale: size of the re-criticality peaks", color=INK, fontsize=11)
    fig.tight_layout()
    fig.savefig(os.path.join(here, "power_long_linear.png"))
    plt.close(fig)

    # Figures 4-5: model-only states (one quantity per chart, no dual axis).
    for col, ylabel, fname in (("primary_pressure_mpa", "primary pressure, MPa", "pressure.png"),
                               ("peak_kernel_k", "hottest fuel zone (R-Z) / kernel (one-node), K", "peak_fuel.png"),
                               ("centre_fuel_k", "centre fuel (R-Z), K", "centre_fuel.png")):
        fig, ax = plt.subplots(figsize=(12, 4.2), dpi=130)
        for key, label, colour, ls in MODEL:
            if key in runs:
                r = runs[key]
                ys = r[col]
                if all(y != y for y in ys):
                    continue
                ax.plot(r["t_after"], ys, color=colour, linestyle=ls, linewidth=2, label=label)
        ax.set_xlim(-600, 10800)
        style(ax, "time after the trip / rupture, s", ylabel)
        ax.legend(frameon=False, fontsize=8)
        fig.tight_layout()
        fig.savefig(os.path.join(here, fname))
        plt.close(fig)


if __name__ == "__main__":
    if len(sys.argv) == 5 and sys.argv[1] == "--decimate":
        decimate(sys.argv[2], sys.argv[3], float(sys.argv[4]))
    else:
        main()
