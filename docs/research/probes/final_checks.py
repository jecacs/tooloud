"""Small Linux review fixtures. No project implementation, devices or plugins."""
from fractions import Fraction as F
import hashlib
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile


def half_up(value):
    return (2 * value.numerator + value.denominator) // (2 * value.denominator)


def timing():
    # A finite period approximation can cross an exact half-frame boundary.
    unit = 282_240_000 << 32
    rate, tempo, beat = 44_100, 176, F(11, 2)
    exact = beat * 60 * rate / tempo
    period = half_up(F(60 * unit, tempo))
    fine = half_up(beat * period)
    seconds, remainder = divmod(fine, unit)
    split = seconds * rate + half_up(F(remainder * rate, unit))
    assert exact == F(165375, 2)
    assert (half_up(exact), half_up(beat * period * rate / unit), split) == (82688, 82687, 82687)
    print("half frame:", exact, "reference", half_up(exact), "rounded period", split)
    # A safe width on the random sample is not a bound for unrestricted project lengths.
    widths = []
    for elapsed_seconds in (16_560, 172_800):
        anchor = elapsed_seconds * unit
        denominator = 2**31
        num = (anchor * denominator + period) * 192000
        widths.append((2 * num + unit * denominator).bit_length())
    assert widths == [124, 128]
    print("positive numerator widths for 4.6 h and 48 h:", widths)
    assert [half_up(F(n, 2)) for n in (-3, -1, 1, 3)] == [-1, 0, 1, 2]


def capture(root):
    # Reuse the audit's C writer. A tiny SQLite table models the project-side
    # receipt only. No timing, filesystem or power-loss claims follow from it.
    src = Path(__file__).resolve().parents[1] / "independent-audit/probes/recording/journal_probe.c"
    exe = root / "writer"
    subprocess.run(["cc", "-O2", str(src), "-pthread", "-lz", "-o", str(exe)], check=True)
    take = root / "t1"
    subprocess.run([exe, "writer", take, "48000", "pcm24", "25", root / "shm", "0.125"],
                   check=True, timeout=10)
    wav = root / "checked.wav"
    result = subprocess.check_output([exe, "recover", take, wav, "48000", "pcm24"], text=True)
    assert "closed=1" in result and "committed=6144 " in result
    subprocess.run([exe, "verify", wav, "48000", "pcm24", "6144"], check=True)
    media = take / "take.wav"
    digest = hashlib.sha256(media.read_bytes()).digest()

    for cut in ("after_close", "during_link", "after_commit"):
        path = root / (cut + ".db")
        db = sqlite3.connect(path)
        db.execute("CREATE TABLE receipts (take TEXT PRIMARY KEY, digest BLOB, decision TEXT)")
        db.commit()
        db.close()
        child = os.fork()
        if child == 0:
            try:
                if cut != "after_close":
                    conn = sqlite3.connect(path)
                    conn.execute("BEGIN")
                    conn.execute("INSERT INTO receipts VALUES ('t1', ?, 'linked')", (digest,))
                    if cut == "after_commit":
                        conn.commit()
                os._exit(42)  # No cleanup or reply.
            except BaseException:
                os._exit(1)
        assert os.waitpid(child, 0)[1] == (42 << 8)
        db = sqlite3.connect(path)
        # The proposed closed-only exclusion skips this take at every cut.
        old_scan_finds_take = "closed=0" in result
        offers = 0
        for _ in range(2):
            row = db.execute("SELECT digest, decision FROM receipts WHERE take='t1'").fetchone()
            if row is None:
                offers += 1
                # Simulate the musician accepting the recovery offer.
                with db:
                    db.execute("INSERT INTO receipts VALUES ('t1', ?, 'linked')", (digest,))
            else:
                assert row == (digest, "linked")
        assert not old_scan_finds_take and offers == int(cut != "after_commit")
        assert db.execute("SELECT count(*) FROM receipts").fetchone()[0] == 1
        db.close()
        assert hashlib.sha256(media.read_bytes()).digest() == digest
        print(cut, "open-only scan", old_scan_finds_take, "offers", offers, "receipts", 1)


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O to keep assertions enabled")
    timing()
    with tempfile.TemporaryDirectory() as work:
        capture(Path(work))
