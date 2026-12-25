"""Generate Too Loud's original GP8 Let ring exercise from its open-E fixture."""

from copy import deepcopy
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

FIXTURES = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"

with ZipFile(FIXTURES.parent / "s1-guitar-synthetic.gp") as original:
    root = ET.fromstring(original.read(SCORE))

version = ET.Element("GPVersion")
version.text = "8.1.4"
root.insert(0, version)
notes = root.find("Notes")
high_e = notes.find("Note")
for identifier, step, octave, string, midi in (
    ("1", "E", 3, 0, 40),
    ("2", "B", 4, 4, 59),
    ("3", "E", 5, 5, 64),
):
    note = deepcopy(high_e)
    note.set("id", identifier)
    properties = note.find("Properties")
    properties.find("Property[@name='String']/String").text = str(string)
    properties.find("Property[@name='Midi']/Number").text = str(midi)
    for name, shift in (("ConcertPitch", 0), ("TransposedPitch", 1)):
        pitch = properties.find(f"Property[@name='{name}']/Pitch")
        pitch.find("Step").text = step
        pitch.find("Octave").text = str(octave + shift)
    notes.append(note)

ET.SubElement(high_e, "LetRing")
beats = root.find("Beats")
beats[0].find("Notes").text = "1 0"
ET.SubElement(beats[1], "Notes").text = "2"
ET.SubElement(beats[2], "Notes").text = "3"

# Stored members with fixed DOS timestamps make regeneration byte-for-byte.
with ZipFile(FIXTURES / "ring.gp", "w") as archive:
    archive.writestr(ZipInfo("VERSION", (1980, 1, 1, 0, 0, 0)), b"7.0")
    archive.writestr(
        ZipInfo(SCORE, (1980, 1, 1, 0, 0, 0)),
        ET.tostring(root, encoding="utf-8", xml_declaration=True),
    )
