# SPDX-License-Identifier: AGPL-3.0-only
# With a third argument of 7 or 11: turn every ACE law-9 (evaporation) energy law of a Type-1 table into law 7
# (Maxwell, same layout) or law 11 (Watt, a(E) = T(E), b = 2 per MeV).
# With "total" or "poly": keep only a total nu-bar (the table's own tabulated
# one, or the polynomial 2.4 + 0.1 E[MeV]) and drop the delayed blocks.
# With "prompt": keep only the prompt nu-bar, delayed blocks untouched.
# With "edep": make each delayed group's probability vary with energy (its
# last value scaled by 0.9).
# With "mixed" (a coherent-elastic thermal table): add an incoherent elastic
# block of made-up numbers and set NXS(5) = 5 (mixed elastic).
import sys
src, out, law = sys.argv[1], sys.argv[2], sys.argv[3]
nu_mode = law if law in ('total', 'poly', 'prompt', 'edep', 'mixed') else None
law = 0 if nu_mode else int(law)
lines = open(src).read().split('\n')
head, body = lines[:12], lines[12:]
nxs = [int(x) for x in ' '.join(head[6:8]).split()]
jxs = [int(x) for x in ' '.join(head[8:12]).split()]
tok = [t for l in body for t in l.split()]
n = nxs[0]
tok = tok[:n]
x = lambda i: float(tok[i - 1])
ldlw, dlw, nr = jxs[9], jxs[10], nxs[4]
done = 0
for r in range(0 if nu_mode else nr):
    loc = dlw + int(x(ldlw + r)) - 1
    while True:
        lnw, this, idat = int(x(loc)), int(x(loc + 1)), int(x(loc + 2))
        if this == 9:
            tok[loc] = str(law)
            if law == 11:
                p = dlw + idat - 1
                nreg = int(x(p))
                q = p + 1 + 2 * nreg
                ne = int(x(q))
                table = tok[p - 1: q + 2 * ne]
                u = tok[q + 2 * ne]
                b = table[: 1 + 2 * nreg + 1 + ne] + ['2.00000000000E+00'] * ne
                tok[loc + 1] = str(len(tok) + 1 - dlw + 1)
                tok += table + b + [u]
            done += 1
        if lnw == 0:
            break
        loc = dlw + lnw - 1
if nu_mode == 'mixed':
    assert nxs[4] == 4, 'expected coherent elastic'
    real = lambda v: ['%.11E' % u for u in v]
    jxs[6] = len(tok) + 1
    tok += ['3'] + real([1.0e-11, 1.0e-7, 4.0e-6]) + real([1.0, 0.8, 0.5])
    jxs[8] = len(tok) + 1
    tok += real([-0.5, 0.5, -0.25, 0.75, -0.125, 0.875])
    nxs[4], nxs[7] = 5, 1
    done = 1
elif nu_mode == 'prompt':
    nu = jxs[1]
    assert int(float(tok[nu - 1])) < 0, 'expected both prompt and total nu-bar'
    assert jxs[23] > 0, 'expected delayed nu-bar'
    jxs[1] = nu + 1
    done = 1
elif nu_mode == 'edep':
    at = jxs[24]
    for group in range(nxs[7]):
        nreg = int(float(tok[at]))
        ne = int(float(tok[at + 1 + 2 * nreg]))
        assert ne >= 2
        last = at + 2 + 2 * nreg + 2 * ne - 1
        tok[last] = '%.11E' % (0.9 * float(tok[last]))
        at += 3 + 2 * nreg + 2 * ne
        done += 1
elif nu_mode:
    nu = jxs[1]
    head_value = int(float(tok[nu - 1]))
    assert head_value < 0, 'expected both prompt and total nu-bar'
    if nu_mode == 'total':
        jxs[1] = nu - head_value + 1
    else:
        jxs[1] = len(tok) + 1
        tok += ['1', '2', '2.40000000000E+00', '1.00000000000E-01']
    jxs[23] = jxs[24] = jxs[25] = jxs[26] = 0
    nxs[7] = 0
    done = 1
assert done, 'no law 9 found'
nxs[0] = len(tok)
ints = lambda v: ''.join('%9d' % i for i in v)
head[6], head[7] = ints(nxs[:8]), ints(nxs[8:])
for line in range(4):
    head[8 + line] = ints(jxs[8 * line:8 * line + 8])
def fmt(t):
    return ('%20d' % int(t)) if ('.' not in t and 'E' not in t) else ('%20s' % t)
body = [''.join(fmt(t) for t in tok[i:i + 4]) for i in range(0, len(tok), 4)]
open(out, 'w').write('\n'.join(head + body) + '\n')
print(out, 'laws changed:', done)
