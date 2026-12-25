"""Generate Too Loud's original two-guitar GP8 test exercise."""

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
root.find("MasterTrack/Tracks").text = "9 3"
root.find("MasterBars/MasterBar/Bars").text = "10 11"

# Deliberately declare the tracks in a different order than MasterTrack.
first = root.find("Tracks/Track")
first.set("id", "9")
first.find("Name").text = "First exercise guitar"
second = deepcopy(first)
second.set("id", "3")
second.find("Name").text = "Second exercise guitar"
root.find("Tracks").insert(0, second)

bar = root.find("Bars/Bar")
bar.set("id", "10")
bar.find("Voices").text = "10 -1 -1 -1"
second_bar = deepcopy(bar)
second_bar.set("id", "11")
second_bar.find("Voices").text = "11 -1 -1 -1"
root.find("Bars").append(second_bar)

voice = root.find("Voices/Voice")
voice.set("id", "10")
second_voice = deepcopy(voice)
second_voice.set("id", "11")
second_voice.find("Beats").text = "0 0 2 3"
root.find("Voices").append(second_voice)

with ZipFile(FIXTURES / "duo.gp", "w") as archive:
    archive.writestr(ZipInfo("VERSION"), b"7.0")
    archive.writestr(ZipInfo(SCORE), ET.tostring(root, encoding="utf-8", xml_declaration=True))
