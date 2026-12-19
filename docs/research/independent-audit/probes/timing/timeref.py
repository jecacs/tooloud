"""Exact reference arithmetic for the timing audit (Python Fraction / big int ground truth)."""
from fractions import Fraction as F
from math import floor, gcd

RATES = [44_100, 48_000, 88_200, 96_000, 192_000]


def round_half_up(x: F) -> int:
    """Nearest integer, exact half rounded toward +infinity (matches project-core for x >= 0)."""
    return floor(x + F(1, 2))


def round_half_even(x: F) -> int:
    return round(x)  # Fraction.__round__ is banker's rounding


class StepTempoMap:
    """Step tempo map: list of (start_quarter: Fraction, qpm: Fraction), first start must be 0.

    Exact elapsed seconds are integrated segment by segment with Fractions (no rounding)."""

    def __init__(self, points):
        pts = sorted((F(b), F(q)) for b, q in points)
        assert pts[0][0] == 0
        for (b0, _), (b1, _) in zip(pts, pts[1:]):
            assert b1 > b0, "duplicate/ambiguous tempo change"
        self.points = pts
        # exact anchor seconds of every point
        self.anchor = [F(0)]
        for (b0, q0), (b1, _) in zip(pts, pts[1:]):
            self.anchor.append(self.anchor[-1] + (b1 - b0) * 60 / q0)

    def seg_index(self, b):
        lo, hi = 0, len(self.points) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if self.points[mid][0] <= b:  # boundary owned by the new segment
                lo = mid
            else:
                hi = mid - 1
        return lo

    def seconds(self, b) -> F:
        b = F(b)
        i = self.seg_index(b)
        b0, q0 = self.points[i]
        return self.anchor[i] + (b - b0) * 60 / q0

    def frame(self, b, sr) -> int:
        return round_half_up(self.seconds(b) * sr)

    def beats_at_seconds(self, s) -> F:
        s = F(s)
        lo, hi = 0, len(self.anchor) - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if self.anchor[mid] <= s:
                lo = mid
            else:
                hi = mid - 1
        b0, q0 = self.points[lo]
        return b0 + (s - self.anchor[lo]) * q0 / 60


def bits(n: int) -> int:
    return abs(n).bit_length()
