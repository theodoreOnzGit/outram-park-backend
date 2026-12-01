"""Extract IAEA-TECDOC-1382 part 2, Fig. 4.53 ("Fuel and RPV temperature
distribution following DLOFC", printed p. 319, PDF page 93) from the PDF's
VECTOR paths (not a raster): every curve point is a path coordinate.

Run (2026-12-01):
  pdftocairo -svg -f 93 -l 93 iaea-tecdoc-1382-part2.pdf page93.svg
  python3 -I tecdoc1382_fig4_53_extract.py page93.svg > tecdoc1382_fig4_53_dlofc.csv

Path index ranges were identified by inspection of that SVG (style, extent,
and the legend): T-BASE = 752-760 (solid polyline, flipped y), T-SURFACE =
761-867, T-MAX PV = 868-974, T-AVG PV = 975-1063 (dash/dot pieces drawn as
small filled outlines in page coordinates; each piece's mean point is taken).
Axis calibration from the gridlines (paths 740-751): t = 0 h at x = 144.0117,
120 h at x = 475.2148; 0 degC at y = 291.9648, 1000 degC at y = 458.2852
(flipped coordinates).
"""
import re
import sys

X0, X1, Y0, Y1 = 144.011719, 475.214844, 291.964844, 458.285156
svg = open(sys.argv[1]).read()
tags = re.findall(r'<path([^>]*)>', svg)


def points(tag):
    d = re.search(r' d="([^"]*)"', tag).group(1)
    nums = [float(v) for v in re.findall(r'-?\d+\.?\d*', d)]
    pts = list(zip(nums[0::2], nums[1::2]))
    flipped = 'matrix(1, 0, 0, -1, 0, 842)' in tag
    return [(x, y if flipped else 842.0 - y) for x, y in pts]


def to_data(x, y):
    return (120.0 * (x - X0) / (X1 - X0), 1000.0 * (y - Y0) / (Y1 - Y0))


series = {}
base = []
for i in range(752, 761):
    base.extend(points(tags[i]))
series['T-BASE'] = [to_data(x, y) for x, y in base]
for name, (a, b) in {'T-SURFACE': (761, 867), 'T-MAX PV': (868, 974), 'T-AVG PV': (975, 1063)}.items():
    out = []
    for i in range(a, b + 1):
        pts = points(tags[i])
        mx = sum(p[0] for p in pts) / len(pts)
        my = sum(p[1] for p in pts) / len(pts)
        out.append(to_data(mx, my))
    series[name] = out

print('# IAEA-TECDOC-1382 (2003) part 2, Fig. 4.53 "Fuel and RPV temperature distribution following DLOFC", printed p. 319;'
      ' extracted 2026-12-01 from the PDF vector paths by tecdoc1382_fig4_53_extract.py (AI extraction, not a human digitisation)')
print('series,time_h,temperature_c')
for name, pts in series.items():
    last = None
    # In drawn order: the paths run in time, and the near-vertical drop at
    # t = 0 has several points at one time, which a sort would scramble.
    for t, c in pts:
        row = (round(t, 4), round(c, 2))
        if row != last:
            print(f'{name},{row[0]},{row[1]}')
            last = row
