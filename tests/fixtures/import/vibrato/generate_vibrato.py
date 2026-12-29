#!/usr/bin/env python3
"""Build original two-bar vibrato exercises in the three import envelopes."""

from copy import deepcopy
from pathlib import Path
from struct import pack_into, pack
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

HERE = Path(__file__).resolve().parent
SCORE = "Content/score.gpif"
SECTOR = 4096


def make_xml(modern, reverse, compound=False):
    if modern:
        with ZipFile(HERE.parent / "dynamics/explicit-levels.gp") as archive:
            root = ET.fromstring(archive.read(SCORE))
    else:
        root = ET.parse(HERE.parent / "legacy/open-e.gpif").getroot()
        ET.SubElement(root, "GPVersion").text = "6.1.4"
        low = root.find("./Notes/Note[@id='1']/Properties")
        ET.SubElement(ET.SubElement(low, "Property", name="Muted"), "Enable")

    notes = root.find("Notes")
    high, _ = notes
    ET.SubElement(high, "Vibrato").text = "Slight"
    for index, string, fret, midi, name, octave in (
        (2, 5, 0, 64, "E", 5),
        (3, 4, 1, 60, "C", 5),
        (4, 1, 2, 47, "B", 3),
    ):
        note = ET.SubElement(notes, "Note", id=str(index))
        props = ET.SubElement(note, "Properties")
        for prop, tag, value in (("String", "String", string), ("Fret", "Fret", fret)):
            ET.SubElement(ET.SubElement(props, "Property", name=prop), tag).text = str(value)
        if modern:
            ET.SubElement(ET.SubElement(props, "Property", name="Midi"), "Number").text = str(midi)
            for prop, shift in (("ConcertPitch", 0), ("TransposedPitch", 1)):
                pitch = ET.SubElement(ET.SubElement(props, "Property", name=prop), "Pitch")
                ET.SubElement(pitch, "Step").text = name
                ET.SubElement(pitch, "Accidental")
                ET.SubElement(pitch, "Octave").text = str(octave + shift)
        if index == 3:
            ET.SubElement(note, "Vibrato").text = "Wide"

    master = deepcopy(root.find("./MasterBars/MasterBar"))
    master.find("Bars").text = "1"
    root.find("MasterBars").append(master)
    second_bar = deepcopy(root.find("./Bars/Bar"))
    second_bar.set("id", "1")
    second_bar.find("Voices").text = "1 -1 -1 -1"
    root.find("Bars").append(second_bar)
    voices = root.find("Voices")
    voices[0].find("Beats").text = "0 1 0 3"
    ET.SubElement(ET.SubElement(voices, "Voice", id="1"), "Beats").text = "2 1 4 1"

    rhythms = root.find("Rhythms")
    rhythms[:] = [rhythms.find("Rhythm[@id='0']")]
    if compound:
        for time in root.findall("./MasterBars/MasterBar/Time"):
            time.text = "12/8"
        ET.SubElement(rhythms[0], "AugmentationDot", count="1")
    beats = root.find("Beats")
    beats[:] = []
    for index, refs, dynamic, width in (
        (0, "0 1", "F", "Wide"),
        (1, "", "P", None),
        (2, "0", "MF", None),
        (3, "2 3", "MF", "Slight"),
        (4, "4", "F", None),
    ):
        beat = ET.SubElement(beats, "Beat", id=str(index))
        ET.SubElement(beat, "Rhythm", ref="0")
        if refs:
            ET.SubElement(beat, "Notes").text = " ".join(reversed(refs.split())) if reverse else refs
        ET.SubElement(beat, "Dynamic").text = dynamic if modern else "F"
        if width:
            props = ET.SubElement(beat, "Properties")
            mark = ET.SubElement(props, "Property", name="VibratoWTremBar")
            ET.SubElement(mark, "Strength").text = width
    if reverse:
        notes[:] = reversed(notes)
        beats[:] = reversed(beats)
    return ET.tostring(root, encoding="utf-8", xml_declaration=True)


def bcfs(xml):
    # Allocation map, root, score entry, directory list, then score bytes.
    count = 4 + (len(xml) + SECTOR - 1) // SECTOR
    image = bytearray(4 + count * SECTOR)
    image[:4] = b"BCFS"
    image[4:4 + SECTOR] = b"\xff" * SECTOR
    for bit in range(count - 1):
        image[4 + bit // 8] &= ~(1 << (bit % 8))

    def entry(number, kind, name, size, blocks):
        start = 4 + number * SECTOR
        pack_into("<I", image, start, kind)
        image[start + 4:start + 4 + len(name)] = name
        pack_into("<II", image, start + 0x88, 1, size)
        for index, block in enumerate(blocks):
            pack_into("<I", image, start + 0x94 + 4 * index, block)

    entry(1, 1, b"/", 4, [3])
    entry(2, 2, b"score.gpif", len(xml), range(4, count))
    pack_into("<I", image, 4 + 3 * SECTOR, 2)
    image[4 + 4 * SECTOR:4 + 4 * SECTOR + len(xml)] = xml
    return image


def bcfz(image):
    # Literal packets of at most three bytes. The last byte has its own packet.
    output = bytearray(b"BCFZ" + pack("<I", len(image)))
    cursor = 0

    def write(value, size):
        nonlocal cursor
        for shift in range(size - 1, -1, -1):
            if cursor == 0:
                output.append(0)
            output[-1] |= ((value >> shift) & 1) << (7 - cursor)
            cursor = (cursor + 1) % 8

    for start in range(0, len(image) - 1, 3):
        part = image[start:min(start + 3, len(image) - 1)]
        write(0, 1)
        write(len(part) & 1, 1)
        write(len(part) >> 1, 1)
        for byte in part:
            write(byte, 8)
    write(0b010, 3)
    write(image[-1], 8)
    return output


def main():
    for reverse, compound, name in (
        (False, False, "mixed-reused"),
        (True, False, "mixed-reversed"),
        (True, True, "compound-reversed"),
    ):
        with ZipFile(HERE / f"{name}.gp", "w") as archive:
            archive.writestr(ZipInfo("VERSION"), b"7.0")
            archive.writestr(ZipInfo(SCORE), make_xml(modern=True, reverse=reverse, compound=compound))
        legacy = bcfs(make_xml(modern=False, reverse=reverse, compound=compound))
        (HERE / f"{name}-bcfs.gpx").write_bytes(legacy)
        (HERE / f"{name}-bcfz.gpx").write_bytes(bcfz(legacy))


if __name__ == "__main__":
    main()
