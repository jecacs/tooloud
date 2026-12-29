#!/usr/bin/env python3
"""Generate and verify Too Loud's original GP7 bend exercises."""

import argparse
from pathlib import Path
import runpy
from xml.etree import ElementTree as ET

DIRECTORY = Path(__file__).resolve().parent
GP7 = runpy.run_path(DIRECTORY.parent / "transitions" / "generate_transitions.py")


def exercise(curve=(), *, sibling=False, reused=False, marker=True, spelling=""):
    opening = ("2", "1") if sibling else ("1",)
    third = ("1",) if reused else ()
    root = GP7["score"]([[opening, ("0",), third, ()]], {"2": (4, 8, 67, "G", 5)})
    properties = root.find("./Notes/Note[@id='1']/Properties")
    if spelling:
        # F sharp and G flat both sound at MIDI 66, string 1 fret 2.
        properties.find("Property[@name='Fret']/Fret").text = "2"
        properties.find("Property[@name='Midi']/Number").text = "66"
        for name in ("ConcertPitch", "TransposedPitch"):
            pitch = properties.find(f"Property[@name='{name}']/Pitch")
            pitch.find("Step").text = "G" if spelling == "b" else "F"
            pitch.find("Accidental").text = spelling
    if not curve:
        return root
    if marker:
        ET.SubElement(ET.SubElement(properties, "Property", name="Bended"), "Enable")

    def number(name, value):
        ET.SubElement(ET.SubElement(properties, "Property", name=f"Bend{name}"), "Float").text = str(value)

    number("OriginOffset", 0)
    number("OriginValue", curve[0][1] * 25)
    number("DestinationOffset", 100)
    number("DestinationValue", curve[-1][1] * 25)
    if len(curve) > 2:
        number("MiddleValue", curve[1][1] * 25)
        for index, (offset, _) in enumerate(curve[1:-1], 1):
            number(f"MiddleOffset{index}", offset)
    return root


def fixtures():
    early = ((0, 0), (50, 4), (100, 4))
    yield "gp7-clean", exercise(sibling=True)
    yield "gp7-early-sibling", exercise(early, sibling=True)
    tempo = exercise(early, sibling=True)
    tempo.find("MasterTrack").append(ET.fromstring(
        "<Automations><Automation><Type>Tempo</Type><Linear>false</Linear>"
        "<Bar>0</Bar><Position>0</Position><Visible>true</Visible>"
        "<Value>120 2</Value></Automation></Automations>"
    ))
    yield "gp7-tempo", tempo
    yield "gp7-late", exercise(((0, 0), (73, 4), (100, 4)))
    yield "gp7-rise", exercise(((0, 0), (100, 4)))
    yield "gp7-prebend", exercise(((0, 4), (100, 4)))
    yield "gp7-release", exercise(((0, 4), (100, 0)))
    yield "gp7-arch", exercise(((0, 0), (23, 4), (100, 0)))
    yield "gp7-plateau", exercise(((0, 0), (23, 4), (79, 4), (100, 0)))
    yield "gp7-reused", exercise(early, sibling=True, reused=True)
    yield "gp7-flat-quarter", exercise(((0, 1), (100, 1)), spelling="b")
    yield "gp7-flat-raised", exercise(((0, 4), (100, 4)), spelling="b")
    yield "gp7-sharp", exercise(early, spelling="#")
    yield "gp7-missing-marker", exercise(early, sibling=True, marker=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare every generated archive byte for byte")
    args = parser.parse_args()
    for name, root in fixtures():
        path = DIRECTORY / (name + ".gp")
        data = GP7["archive_bytes"](root)
        if args.check:
            if path.read_bytes() != data:
                raise SystemExit(f"Fixture differs: {path.name}")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
