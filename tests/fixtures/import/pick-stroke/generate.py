#!/usr/bin/env python3
"""Build a pair of original, one-bar exercises for pick-direction import."""

import argparse
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"

LAYOUT = """<GPIF>
  <GPVersion>7.2</GPVersion>
  <MasterTrack><Tracks>0</Tracks><Automations><Automation>
    <Type>Tempo</Type><Linear>false</Linear><Bar>0</Bar><Position>0</Position>
    <Visible>true</Visible><Value>120 2</Value>
  </Automation></Automations></MasterTrack>
  <Tracks><Track id="0"><Name>Guitar</Name>
    <Transpose><Chromatic>0</Chromatic><Octave>-1</Octave></Transpose>
    <GeneralMidi><Program>24</Program></GeneralMidi>
    <Staves><Staff><Properties>
      <Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property>
      <Property name="CapoFret"><Fret>0</Fret></Property>
    </Properties></Staff></Staves>
  </Track></Tracks>
  <MasterBars><MasterBar>
    <Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode></Key>
    <Time>4/4</Time><Bars>0</Bars>
  </MasterBar></MasterBars>
  <Bars><Bar id="0"><Clef>G2</Clef><Voices>0 -1 -1 -1</Voices></Bar></Bars>
  <Voices><Voice id="0"><Beats>0 1 0 1 2 3</Beats></Voice></Voices>
  <Beats><Beat id="0"><Rhythm ref="0"/><Notes>0</Notes><Dynamic>F</Dynamic><Properties>
    <Property name="PrimaryPickupTone"><Float>0.5</Float></Property>
    <Property name="PrimaryPickupVolume"><Float>0.5</Float></Property>
  </Properties></Beat><Beat id="1"><Rhythm ref="0"/><Notes>1</Notes><Dynamic>F</Dynamic></Beat>
  <Beat id="2"><Rhythm ref="1"/><Notes>0 2 3</Notes><Dynamic>F</Dynamic></Beat>
  <Beat id="3"><Rhythm ref="1"/><Dynamic>F</Dynamic></Beat></Beats>
  <Notes/>
  <Rhythms><Rhythm id="0"><NoteValue>Eighth</NoteValue></Rhythm>
    <Rhythm id="1"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms>
</GPIF>"""


def add_note(notes, note_id, string, fret, midi, name):
    note = ET.SubElement(notes, "Note", id=str(note_id))
    props = ET.SubElement(note, "Properties")
    for prop, tag, value in (("String", "String", string), ("Fret", "Fret", fret),
                             ("Midi", "Number", midi)):
        ET.SubElement(ET.SubElement(props, "Property", name=prop), tag).text = str(value)
    for prop, octave in (("ConcertPitch", 5 if midi >= 60 else 4),
                         ("TransposedPitch", 6 if midi >= 60 else 5)):
        pitch = ET.SubElement(ET.SubElement(props, "Property", name=prop), "Pitch")
        ET.SubElement(pitch, "Step").text = name
        ET.SubElement(pitch, "Accidental")
        ET.SubElement(pitch, "Octave").text = str(octave)


def score():
    root = ET.fromstring(LAYOUT)
    notes = root.find("Notes")
    for record in ((0, 5, 0, 64, "E"), (1, 4, 1, 60, "C"),
                   (2, 4, 0, 59, "B"), (3, 3, 0, 55, "G")):
        add_note(notes, *record)
    return root


def package(root):
    ET.indent(root, space="  ")
    output = BytesIO()
    with ZipFile(output, "w") as archive:
        archive.writestr(ZipInfo("VERSION"), b"7.0")
        archive.writestr(ZipInfo(SCORE), ET.tostring(root, encoding="utf-8", xml_declaration=True))
    return output.getvalue()


def marked_score():
    root = score()
    up = root.find("./Beats/Beat[@id='0']/Properties")
    down = ET.SubElement(root.find("./Beats/Beat[@id='1']"), "Properties")
    for props, direction in ((up, "Up"), (down, "Down")):
        ET.SubElement(ET.SubElement(props, "Property", name="PickStroke"),
                      "Direction").text = direction
    return root


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare without writing fixtures")
    check = parser.parse_args().check
    plain = package(score())
    marked = marked_score()
    repeated = package(marked)

    # After removing the two declarations, both archives must serialize identically.
    props = marked.find("./Beats/Beat[@id='0']/Properties")
    props.remove(props.find("Property[@name='PickStroke']"))
    beat = marked.find("./Beats/Beat[@id='1']")
    beat.remove(beat.find("Properties"))
    assert package(marked) == plain

    for filename, data in (("plain.gp", plain), ("repeated.gp", repeated)):
        path = HERE / filename
        if check:
            if path.read_bytes() != data:
                raise SystemExit(f"{filename} differs from deterministic output")
            print(f"{filename}: exact match")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
