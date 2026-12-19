import json, math, os, sys

def rel(a, b):
    denom = max(abs(a), abs(b), 1e-30)
    return abs(a - b) / denom

def max_state_rel(a, b):
    dr = max(rel(a["r"][i], b["r"][i]) for i in range(3))
    du = max(rel(a["u"][i], b["u"][i]) for i in range(3))
    de = rel(a["E"], b["E"])
    return max(dr, du, de), dr, du, de

base = os.path.dirname(os.path.abspath(__file__))
cases = sys.argv[1:] or ["godiva", "jemima", "hst009", "lct008"]
for case in cases:
    omc_p = os.path.join(base, case, "openmc_tracks.json")
    out_p = os.path.join(base, case, "outram_tracks.json")
    if not (os.path.exists(omc_p) and os.path.exists(out_p)):
        print(f"{case}: missing JSON")
        continue
    omc = json.load(open(omc_p))
    out = json.load(open(out_p))
    exact = 0
    near = 0
    div = []
    worst_near = 0.0
    for tr_a, tr_b in zip(omc, out):
        sa, sb = tr_a["states"], tr_b["states"]
        n = min(len(sa), len(sb))
        bad = None
        tr_worst = 0.0
        for si in range(n):
            mr, dr, du, de = max_state_rel(sa[si], sb[si])
            tr_worst = max(tr_worst, mr)
            if mr > 1e-11:
                bad = (si, mr, dr, du, de, sa[si], sb[si])
                break
        if bad is None and len(sa) == len(sb):
            if tr_worst == 0.0:
                exact += 1
            else:
                near += 1
                worst_near = max(worst_near, tr_worst)
        else:
            div.append((tr_a["id"], len(sa), len(sb), bad))
    print(f"=== {case.upper()} === exact={exact}/20  near(<=1e-11)={near}/20 (worst={worst_near:.2e})  diverged={len(div)}/20")
    for tid, la, lb, bad in div[:8]:
        if bad is None:
            print(f"  id={tid}: len mismatch omc={la} out={lb} (all {min(la,lb)} matched)")
        else:
            si, mr, dr, du, de, a, b = bad
            print(f"  id={tid} state[{si}/{la} vs {lb}] ({b['ev']}): max_rel={mr:.3e} (dr={dr:.2e} du={du:.2e} de={de:.2e})")
            print(f"    OMC: r={a['r']} u={a['u']} E={a['E']:.12g}")
            print(f"    OUT: r={b['r']} u={b['u']} E={b['E']:.12g}")
