#!/usr/bin/env python3
"""Regenerate the original dynamic and paired Guitar Pro exercises."""

import argparse
from hashlib import sha256
from io import BytesIO
from pathlib import Path
from zipfile import ZipFile, ZipInfo

FIXTURES = Path(__file__).resolve().parent


def archive_bytes(score):
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        for name, data in [("VERSION", b"7.0"), ("Content/score.gpif", score)]:
            # ZipInfo also gives both stored entries the fixed DOS timestamp.
            member = ZipInfo(name)
            member.create_system = 3
            member.external_attr = 0o600 << 16
            archive.writestr(member, data)
    return buffer.getvalue()


def replace_once(score, before, after, *, expected=1):
    occurrences = score.count(before)
    if occurrences != expected:
        raise ValueError(f"Unexpected count for GPIF fixture field {before!r}: {occurrences}")
    return score.replace(before, after, 1)


def fixtures():
    levels = (FIXTURES / "dynamics/explicit-levels.gpif").read_bytes()
    paired = (FIXTURES / "paired/two-voices.gpif").read_bytes()
    with_rest = replace_once(
        paired, b"<Notes>2</Notes><Dynamic>MF</Dynamic>", b"<Dynamic>MF</Dynamic>", expected=3
    )
    gp7 = replace_once(with_rest, b"<GPVersion>8.0.0</GPVersion>", b"<GPVersion>7.2</GPVersion>")
    gp7 = replace_once(
        gp7, b"<EncodingDescription>GP8</EncodingDescription>",
        b"<EncodingDescription>GP7</EncodingDescription>",
    )
    for name, source in (
        ("dynamics/explicit-levels.gp", levels),
        ("paired/two-voices.gp", paired),
        ("paired/with-rest.gp", with_rest),
        ("paired/gp7-with-rest.gp", gp7),
    ):
        yield name, archive_bytes(source)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare the archives byte for byte")
    args = parser.parse_args()
    for name, data in fixtures():
        path = FIXTURES / name
        if args.check:
            if not path.is_file() or path.read_bytes() != data:
                raise SystemExit(f"Fixture missing or different: {name}")
            print(f"{sha256(data).hexdigest()}  {name}")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
