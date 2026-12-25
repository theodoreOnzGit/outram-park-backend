"""OpenMC's `openmc::faddeeva` on a fixed grid.

Run with PETIR's maths shim preloaded:
    LD_PRELOAD=<libpetir_libm_shim.so> \
        python3 faddeeva_ref.py <libopenmc.so>
Prints the number of points and the FNV-1a digest of every (re, im) bit pattern.
"""
import ctypes
import struct
import sys


class Complex(ctypes.Structure):
    """`std::complex<double>`, passed and returned in two SSE registers."""
    _fields_ = [("re", ctypes.c_double), ("im", ctypes.c_double)]


faddeeva = ctypes.CDLL(sys.argv[1])._ZN6openmc8faddeevaESt7complexIdE
faddeeva.argtypes, faddeeva.restype = [Complex], Complex
AXIS = [0.0, 1e-12, 3e-5, 4.9e-4, 5.1e-4, 0.01, 0.3, 1.0, 2.5, 4.9, 5.1, 5.99, 6.01, 6.9, 7.1, 8.5, 9.99, 10.5,
        27.9, 28.1, 44.0, 46.0, 49.0, 51.0, 300.0, 3999.0, 4001.0, 2e7, 6e7]
AXIS += [0.05 * i + 0.013 for i in range(200)]

digest, n = 0xcbf29ce484222325, 0
for x in AXIS:
    for re in (x, -x):
        for im in AXIS:
            for sign in (1.0, -1.0):
                w = faddeeva(Complex(re, sign * im))
                for b in struct.pack("<dd", w.re, w.im):
                    digest = ((digest ^ b) * 0x100000001b3) % 2**64
                n += 1
print(n, format(digest, "016x"))
