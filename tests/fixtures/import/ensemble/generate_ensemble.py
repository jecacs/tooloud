#!/usr/bin/env python3
"""Generate or check Too Loud's original two-guitar GP7 and GP8 exercises."""

import argparse
from copy import deepcopy
from hashlib import sha256
from io import BytesIO
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZipInfo

DIRECTORY = Path(__file__).resolve().parent
SOURCE = DIRECTORY.parent / "paired" / "with-rest.gp"
SOURCE_SHA256 = "78b2cc629f16c550f55b5dda6e1c8bf6ee9bbb12a77e449b668db53c4e0a0f8e"
SCORE = "Content/score.gpif"


def ensemble_score(source):
    root = ET.fromstring(source)
    tracks = root.find("Tracks")
    bars = root.find("Bars")
    voices = root.find("Voices")
    track_template = tracks[0]
    bar_template = bars[0]
    first_voice, second_voice = voices[:2]
    del tracks[:]
    del bars[:]
    del voices[:]

    # MasterTrack defines the part order independently of raw track IDs.
    root.find("MasterTrack/Tracks").text = "5 2"
    for number, track_id, program in ((2, "2", "25"), (1, "5", "24")):
        track = deepcopy(track_template)
        track.set("id", track_id)
        track.find("Name").text = f"Guitar {number}"
        track.find("GeneralMidi/Program").text = program
        tracks.append(track)

    for measure, master in enumerate(root.find("MasterBars")):
        master.remove(master.find("XProperties"))
        first_bar_id = 2 * measure
        master.find("Bars").text = f"{first_bar_id} {first_bar_id + 1}"
        for part, templates in enumerate(((first_voice,), (first_voice, second_voice))):
            bar_id = first_bar_id + part
            bar = deepcopy(bar_template)
            bar.set("id", str(bar_id))
            slots = ["-1"] * 4
            for lane, template in enumerate(templates):
                voice = deepcopy(template)
                slots[lane] = str(2 * bar_id + lane)
                voice.set("id", slots[lane])
                if part == 1 and lane == 0:
                    beats = voice.find("Beats")
                    beats.text = " ".join(reversed(beats.text.split()))
                voices.append(voice)
            bar.find("Voices").text = " ".join(slots)
            bars.append(bar)
    return root


def add_quarter_chords(score):
    notes = score.find("Notes")
    tone = deepcopy(notes.find("Note[@id='2']"))
    tone.set("id", "3")
    properties = tone.find("Properties")
    properties.find("Property[@name='String']/String").text = "3"
    properties.find("Property[@name='Fret']/Fret").text = "0"
    for name, octave in (("ConcertPitch", "4"), ("TransposedPitch", "5")):
        pitch = properties.find(f"Property[@name='{name}']/Pitch")
        pitch.find("Step").text = "G"
        pitch.find("Octave").text = octave
    notes.append(tone)
    score.find("Beats/Beat[@id='4']/Notes").text = "2 3"


def archive_bytes(score, marker):
    buffer = BytesIO()
    with ZipFile(buffer, "w") as archive:
        # ZipInfo defaults to stored entries with a fixed timestamp.
        archive.writestr(ZipInfo("VERSION"), marker)
        archive.writestr(ZipInfo(SCORE), ET.tostring(score, encoding="utf-8", xml_declaration=True))
    return buffer.getvalue()


def fixtures():
    source = SOURCE.read_bytes()
    if sha256(source).hexdigest() != SOURCE_SHA256:
        raise SystemExit(f"Source fixture differs: {SOURCE.name}")
    with ZipFile(BytesIO(source)) as archive:
        marker = archive.read("VERSION")
        score = ensemble_score(archive.read(SCORE))

    yield "mixed.gp", archive_bytes(score, marker)
    chords = deepcopy(score)
    add_quarter_chords(chords)
    yield "chords.gp", archive_bytes(chords, marker)
    score.find("GPVersion").text = "7.2"
    score.find("Encoding/EncodingDescription").text = "GP7"
    yield "mixed-gp7.gp", archive_bytes(score, marker)
    add_quarter_chords(score)
    yield "chords-gp7.gp", archive_bytes(score, marker)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare the archives byte for byte")
    args = parser.parse_args()
    for name, data in fixtures():
        path = DIRECTORY / name
        if args.check:
            if not path.is_file() or path.read_bytes() != data:
                raise SystemExit(f"Fixture missing or different: {name}")
            print(f"{sha256(data).hexdigest()}  {name}")
        else:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
