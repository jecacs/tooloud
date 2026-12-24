#!/usr/bin/env python3
"""Encode the existing Too Loud S1 g1 note and the import fixture rests as GPIF."""

from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

DIRECTORY = Path(__file__).resolve().parent


def gpif():
    return ET.fromstring("""<GPIF>
  <MasterTrack><Tracks>0</Tracks></MasterTrack>
  <Tracks><Track id="0"><Name>Guitar</Name>
    <Transpose><Chromatic>0</Chromatic><Octave>-1</Octave></Transpose>
    <GeneralMidi><Program>24</Program></GeneralMidi>
    <Staves><Staff><Properties>
      <Property name="Tuning"><Pitches>40 45 50 55 59 64</Pitches></Property>
      <Property name="CapoFret"><Fret>0</Fret></Property>
    </Properties></Staff></Staves>
  </Track></Tracks>
  <MasterBars><MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key>
    <Time>4/4</Time><Bars>0</Bars>
  </MasterBar></MasterBars>
  <Bars><Bar id="0"><Clef>G2</Clef><Voices>0 -1 -1 -1</Voices></Bar></Bars>
  <Voices><Voice id="0"><Beats>0 1 2 3</Beats></Voice></Voices>
  <Beats>
    <Beat id="0"><Rhythm ref="0"/><Notes>0</Notes></Beat>
    <Beat id="1"><Rhythm ref="0"/></Beat>
    <Beat id="2"><Rhythm ref="0"/></Beat>
    <Beat id="3"><Rhythm ref="0"/></Beat>
  </Beats>
  <Notes><Note id="0"><Properties>
    <Property name="String"><String>5</String></Property>
    <Property name="Fret"><Fret>0</Fret></Property>
    <Property name="Midi"><Number>64</Number></Property>
    <Property name="ConcertPitch"><Pitch><Step>E</Step><Accidental/><Octave>5</Octave></Pitch></Property>
    <Property name="TransposedPitch"><Pitch><Step>E</Step><Accidental/><Octave>6</Octave></Pitch></Property>
  </Properties></Note></Notes>
  <Rhythms><Rhythm id="0"><NoteValue>Quarter</NoteValue></Rhythm></Rhythms>
</GPIF>""")


def write_fixture(filename, root, method):
    score = ET.tostring(root, encoding="utf-8", xml_declaration=True)
    with ZipFile(DIRECTORY / filename, "w") as archive:
        archive.writestr(ZipInfo("VERSION"), b"7.0", compress_type=ZIP_STORED)
        archive.writestr(ZipInfo("Content/score.gpif"), score, compress_type=method)


def main():
    positive = gpif()
    undrawn = {"Automation", "Dynamic", "Tie", "GraceNotes", "Repeat", "Directions"}
    assert undrawn.isdisjoint(element.tag for element in positive.iter())
    write_fixture("s1-guitar-synthetic.gp", positive, ZIP_STORED)

    with_tempo = gpif()
    ET.SubElement(ET.SubElement(with_tempo.find("MasterTrack"), "Automations"), "Automation").extend(
        ET.fromstring(f"<{tag}>{value}</{tag}>")
        for tag, value in (("Type", "Tempo"), ("Linear", "false"), ("Bar", "0"),
                           ("Position", "0"), ("Visible", "true"), ("Value", "90 2"))
    )
    write_fixture("s1-guitar-synthetic-tempo.gp", with_tempo, ZIP_DEFLATED)

    with_dynamic = gpif()
    ET.SubElement(with_dynamic.find("Beats/Beat"), "Dynamic").text = "F"
    write_fixture("s1-guitar-synthetic-dynamic.gp", with_dynamic, ZIP_STORED)


if __name__ == "__main__":
    main()
