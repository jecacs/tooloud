#!/usr/bin/env python3
"""Build deterministic GP7 import fixtures from the synthetic pick control."""

import argparse
from copy import deepcopy
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"
CDATA_TEXT = 'Café & "e\u0301" grad — keep it light'
BEAT_ZERO = b'<Beat id="0">'


def insert(xml, tag, body):
    head, found, tail = xml.partition(tag)
    assert found and tag not in tail
    return head + tag + body + tail


def package(version, xml):
    output = BytesIO()
    with ZipFile(output, "w") as archive:
        archive.writestr(ZipInfo("VERSION"), version)
        archive.writestr(ZipInfo(SCORE), xml)
    return output.getvalue()


def serialize(root):
    ET.indent(root, space="  ")
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def add_cdata(xml, beat_id, text):
    assert len(text) == 32
    tag = f'<Beat id="{beat_id}">'.encode("ascii")
    body = f"\n      <FreeText><![CDATA[{text}]]></FreeText>".encode("utf-8")
    return insert(xml, tag, body)


def grouping(master, padding):
    properties = ET.SubElement(master, "XProperties")
    for prop_id, value in [(1124139010, 4), (1124139264, 1), (1124139265, 1)]:
        ET.SubElement(ET.SubElement(properties, "XProperty", id=str(prop_id)), "Int").text = str(value)
    for prop_id in range(1124139266, 1124139266 + padding):
        ET.SubElement(ET.SubElement(properties, "XProperty", id=str(prop_id)), "Int").text = "0"


def in_two(source, *, bars, blank, eighths, padding):
    root = ET.fromstring(source)
    masters, staff_bars, voices = (root.find(tag) for tag in ("MasterBars", "Bars", "Voices"))
    master_template = deepcopy(masters[0])
    for collection in (masters, staff_bars, voices):
        collection.clear()
    for index in range(bars + int(blank)):
        master = deepcopy(master_template)
        master.find("Time").text = "2/4"
        master.find("Bars").text = str(index)
        grouping(master, padding)
        masters.append(master)
        bar = ET.SubElement(staff_bars, "Bar", id=str(index))
        ET.SubElement(bar, "Clef").text = "G2"
        first_voice = index if index < bars else -1
        ET.SubElement(bar, "Voices").text = f"{first_voice} -1 -1 -1"
        if index < bars:
            voice = ET.SubElement(voices, "Voice", id=str(index))
            ET.SubElement(voice, "Beats").text = "0 1 0 1" if eighths else "0 1"
    for tag in ("Beats", "Notes"):
        del root.find(tag)[2:]
    for note in root.find("Notes"):
        ET.SubElement(note, "InstrumentArticulation").text = "0"
    del root.find("Rhythms")[1]
    root.find("./Rhythms/Rhythm/NoteValue").text = "Eighth" if eighths else "Quarter"
    return root


def adjacent_text(source):
    root = in_two(source, bars=1, blank=False, eighths=True, padding=0)
    root.find("./Voices/Voice/Beats").text = "0 1 2"
    rest = ET.SubElement(root.find("Beats"), "Beat", id="2")
    ET.SubElement(rest, "Rhythm", ref="1")
    ET.SubElement(rest, "Dynamic").text = "F"
    quarter = ET.SubElement(root.find("Rhythms"), "Rhythm", id="1")
    ET.SubElement(quarter, "NoteValue").text = "Quarter"
    xml = add_cdata(serialize(root), 0, "W" * 32)
    return add_cdata(xml, 1, "M" * 32)


def exercises():
    plain = (HERE.parent / "pick-stroke/plain.gp").read_bytes()
    with ZipFile(BytesIO(plain)) as archive:
        version, source = (archive.read(name) for name in ("VERSION", SCORE))
    text = insert(source, BEAT_ZERO, b"\n      <FreeText>Lightly</FreeText>")
    assert package(version, source) == plain
    cdata = in_two(source, bars=1, blank=False, eighths=False, padding=0)
    beat_zero, beat_one = cdata.find("Beats")
    beat_one.append(deepcopy(beat_zero.find("Properties")))
    for beat in (beat_zero, beat_one):
        ET.SubElement(beat, "ConcertPitchStemOrientation").text = "Undefined"
        ET.SubElement(beat, "TransposedPitchStemOrientation").text = "Undefined"
    cdata_xml = add_cdata(serialize(cdata), 1, CDATA_TEXT)
    yield "plain.gp", plain
    yield "text.gp", package(version, text)
    yield "text-cdata.gp", package(version, cdata_xml)
    yield "adjacent.gp", package(version, adjacent_text(source))
    for name, eighths, padding in (
        ("positive.gp", False, 0), ("padded.gp", False, 2), ("padded-eighths.gp", True, 2)
    ):
        xml = serialize(in_two(source, bars=3, blank=True, eighths=eighths, padding=padding))
        yield name, package(version, xml)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare without writing fixtures")
    check = parser.parse_args().check
    for filename, data in exercises():
        path = HERE / filename
        if check:
            if path.read_bytes() != data:
                raise SystemExit(f"{filename} differs from deterministic output")
            print(f"{filename}: exact match")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
