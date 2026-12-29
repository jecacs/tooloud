#!/usr/bin/env python3
"""Generate and verify Too Loud's original GP7 transition exercises."""

import argparse
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

DIRECTORY = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"


def score(rows, extra_notes=(), markers=()):
    root = ET.fromstring("""<GPIF>
  <GPVersion>7.2</GPVersion>
  <MasterTrack><Tracks>0</Tracks></MasterTrack>
  <Tracks><Track id="0"><Name>Guitar</Name>
    <Transpose><Chromatic>0</Chromatic><Octave>-1</Octave></Transpose>
    <GeneralMidi><Program>24</Program></GeneralMidi>
    <Staves><Staff><Properties>
      <Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property>
      <Property name="CapoFret"><Fret>0</Fret></Property>
    </Properties></Staff></Staves>
  </Track></Tracks>
  <MasterBars/><Bars/><Voices/><Beats/><Notes/>
  <Rhythms><Rhythm id="0"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms>
</GPIF>""")
    for number, row in enumerate(rows):
        master_bar = ET.SubElement(root.find("MasterBars"), "MasterBar")
        key = ET.SubElement(master_bar, "Key")
        ET.SubElement(key, "AccidentalCount").text = "1"
        ET.SubElement(key, "Mode").text = "Major"
        ET.SubElement(master_bar, "Time").text = "4/4"
        ET.SubElement(master_bar, "Bars").text = str(number)
        bar = ET.SubElement(root.find("Bars"), "Bar", id=str(number))
        ET.SubElement(bar, "Clef").text = "G2"
        ET.SubElement(bar, "Voices").text = f"{number} -1 -1 -1"
        voice = ET.SubElement(root.find("Voices"), "Voice", id=str(number))
        beats = ET.SubElement(voice, "Beats")
        beat_ids = []
        for ordinal, notes in enumerate(row):
            beat_id = str(number * 4 + ordinal)
            beat_ids.append(beat_id)
            beat = ET.SubElement(root.find("Beats"), "Beat", id=beat_id)
            ET.SubElement(beat, "Rhythm", ref="0")
            if notes:
                ET.SubElement(beat, "Notes").text = " ".join(notes)
        beats.text = " ".join(beat_ids)

    notes = {
        "0": (5, 0, 64, "E", 5),
        "1": (5, 3, 67, "G", 5),
    }
    notes.update(extra_notes)
    used = {note for row in rows for beat in row for note in beat}
    for note_id in sorted(used, reverse=True):
        string, fret, midi, step, octave = notes[note_id]
        props = ET.SubElement(ET.SubElement(root.find("Notes"), "Note", id=note_id), "Properties")
        for name, tag, value in (("String", "String", string), ("Fret", "Fret", fret), ("Midi", "Number", midi)):
            ET.SubElement(ET.SubElement(props, "Property", name=name), tag).text = str(value)
        for name, pitch_octave in (("ConcertPitch", octave), ("TransposedPitch", octave + 1)):
            pitch = ET.SubElement(ET.SubElement(props, "Property", name=name), "Pitch")
            ET.SubElement(pitch, "Step").text = step
            ET.SubElement(pitch, "Accidental")
            ET.SubElement(pitch, "Octave").text = str(pitch_octave)
        for owner, name, tag, value in markers:
            if owner == note_id:
                ET.SubElement(ET.SubElement(props, "Property", name=name), tag).text = value
    return root


def archive_bytes(root):
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        archive.writestr(ZipInfo("VERSION"), b"7.0")
        archive.writestr(ZipInfo(SCORE), ET.tostring(root, encoding="utf-8", xml_declaration=True))
    return buffer.getvalue()


def fixtures():
    up = [("0",), ("1",), (), ()]
    down = [("1",), ("0",), (), ()]
    origin = ("0", "HopoOrigin", "Enable", None)
    destination = ("1", "HopoDestination", "Enable", None)
    yield "clean", score([up])
    for technique, flag in (("shift", "1"), ("legato", "2")):
        yield technique + "-up", score([up], markers=[("0", "Slide", "Flags", flag)])
        yield technique + "-down", score([down], markers=[("1", "Slide", "Flags", flag)])
    yield "hammer-up", score([up], markers=[origin, destination])
    yield "pull-down", score([down], markers=[
        ("1", "HopoOrigin", "Enable", None), ("0", "HopoDestination", "Enable", None),
    ])
    yield "sibling-shift", score(
        [[("2", "0"), ("1", "3"), (), ()]],
        [("2", (0, 0, 40, "E", 3)), ("3", (0, 3, 43, "G", 3))],
        [("2", "Slide", "Flags", "1")],
    )
    yield "reused-origin-definition", score(
        [[("0",), ("1",), ("0",), ("4",)]],
        [("4", (5, 5, 69, "A", 5))],
        [("0", "Slide", "Flags", "1")],
    )
    yield "missing-hopo-destination", score([up], markers=[origin])
    yield "mixed-slide-flags", score([up], markers=[("0", "Slide", "Flags", "3")])
    yield "skipped-rest", score([[("0",), (), ("1",), ()]], markers=[("0", "Slide", "Flags", "1")])
    yield "cross-bar", score([[(), (), (), ("0",)], [("1",), (), (), ()]], markers=[("0", "Slide", "Flags", "1")])
    yield "mixed-chain", score(
        [[(), (), ("3",), ("0",)], [("1",), ("2",), ("6",), ()]],
        {"2": (5, 5, 69, "A", 5), "3": (5, 7, 71, "B", 5), "6": (5, 7, 71, "B", 5)},
        [
            ("3", "HopoOrigin", "Enable", None),
            ("0", "HopoDestination", "Enable", None),
            ("0", "Slide", "Flags", "1"),
            ("1", "Slide", "Flags", "2"),
            ("2", "HopoOrigin", "Enable", None),
            ("6", "HopoDestination", "Enable", None),
        ],
    )
    sibling_vibrato = score(
        [[(), (), (), ("4", "0")], [("1",), (), (), ()]],
        {"4": (4, 5, 64, "E", 5)},
        [("0", "Slide", "Flags", "1")],
    )
    ET.SubElement(sibling_vibrato.find("./Notes/Note[@id='4']"), "Vibrato").text = "Wide"
    yield "sibling-vibrato", sibling_vibrato


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare every generated archive byte for byte")
    args = parser.parse_args()
    for name, root in fixtures():
        path = DIRECTORY / (name + ".gp")
        data = archive_bytes(root)
        if args.check:
            if path.read_bytes() != data:
                raise SystemExit(f"Fixture differs: {path.name}")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
