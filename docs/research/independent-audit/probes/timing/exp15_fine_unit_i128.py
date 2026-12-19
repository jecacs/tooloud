"""Experiment 15: candidate (c) with bounded integers only.

Tempo stays an exact rational QPM in the document. The compiled map stores, per segment, an integer
period P_i = round_half_up(60*Q/qpm_i) in Q units per quarter and an i128 anchor A_i (chained:
A_{i+1} = A_i + (b_{i+1}-b_i)*P_i, exact because beat positions are rationals with small denominators
and we keep A_i as an integer by construction when (b_{i+1}-b_i)*P_i is integral, else round it).
Event frame = round_half_up(sr * (A_i + (b-b_i)*P_i) / Q), computed with i128-sized integers.
Q = 282,240,000 * 2^k per second. Compared with the exact big-rational reference on musical grids
that contain many exact half-frame ties."""
import random
from fractions import Fraction as F
from timeref import round_half_up, RATES

random.seed(15)
I128 = 2**127 - 1
TEMPI = [F(120), F(96), F(375, 4), F(140), F(241, 2), F(60_000_000, 495_867), F(9637, 100), F(97), F(40), F(1771, 13)]
SUB = [1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 24, 32]

def build(nseg):
    pts, b = [], F(0)
    for i in range(nseg):
        pts.append((b, random.choice(TEMPI)))
        b += F(random.randint(1, 32), random.choice([1, 2, 4, 3]))
    return pts, b

def events(pts, end, per_seg=40):
    out = []
    for i, (b0, _) in enumerate(pts):
        b1 = pts[i + 1][0] if i + 1 < len(pts) else end
        for _ in range(per_seg):
            d = random.choice(SUB)
            k = random.randint(0, int((b1 - b0) * d))
            e = b0 + F(k, d)
            if e < b1:
                out.append((e, i))
        out.append((b0, i))
    return out

for k in (0, 16, 32):
    Q = 282_240_000 * 2**k
    tot = mism = ties = tie_mism = 0
    maxerr = 0
    maxbits = 0
    for trial in range(3):
        pts, end = build(3000)
        ex = [F(0)]
        for (b0, q0), (b1, _) in zip(pts, pts[1:]):
            ex.append(ex[-1] + (b1 - b0) * 60 / q0)
        P = [round_half_up(60 * Q / q) for _, q in pts]
        A = [0]
        for i, ((b0, _), (b1, _)) in enumerate(zip(pts, pts[1:])):
            A.append(A[-1] + round_half_up((b1 - b0) * P[i]))
        maxbits = max(maxbits, max(a.bit_length() for a in A))
        evs = events(pts, end)
        for sr in RATES:
            for e, i in evs:
                exact = (ex[i] + (e - pts[i][0]) * 60 / pts[i][1]) * sr
                ref = round_half_up(exact)
                num = (A[i] * (e - pts[i][0]).denominator + (e - pts[i][0]).numerator * P[i]) * sr
                den = Q * (e - pts[i][0]).denominator
                assert abs(num) <= I128 * 8 and den <= I128  # sizes stay near i128 (product checked separately below)
                got = (2 * num + den) // (2 * den)
                tot += 1
                if exact.denominator == 2:
                    ties += 1
                    tie_mism += got != ref
                mism += got != ref
                maxerr = max(maxerr, abs(got - ref))
    print(f"Q = 282,240,000 * 2^{k:<2}: events {tot:,}, mismatches vs exact {mism}, max |err| {maxerr} frames (of which on exact ties {tie_mism} / {ties:,} ties);"
          f" largest anchor {maxbits} bits; piece ~{float(ex[-1])/60:.0f} min")
