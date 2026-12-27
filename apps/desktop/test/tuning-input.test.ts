import { expect, test } from "vitest";
import {
  currentTuningPreset,
  parseOpenPitch,
  presetTuning,
  respellOpenPitch,
  sameTuning,
  stepOpenPitch,
  tuningAccidentalStyle,
} from "../src/editor/tuning.ts";

test("tuning input preserves spelling with ASCII and musical accidental glyphs", () => {
  expect(parseOpenPitch("Bb1")).toEqual({ step: "B", alteration: -1, octave: 1 });
  expect(parseOpenPitch("B♭1")).toEqual(parseOpenPitch("Bb1"));
  expect(parseOpenPitch("F♯1")).toEqual(parseOpenPitch("F#1"));
  expect(parseOpenPitch("B♮1")).toEqual(parseOpenPitch("B1"));
  const flat = parseOpenPitch("Bb1");
  const sharp = parseOpenPitch("A#1");
  if (!flat || !sharp) throw new Error("Missing enharmonic pitches.");
  expect(sameTuning([flat, flat], [flat, flat])).toBe(true);
  expect(sameTuning([flat, sharp], [sharp, flat])).toBe(false);
  expect(presetTuning(9, "standard")).toEqual(["E4", "B3", "G3", "D3", "A2", "E2", "B1", "F♯1", "C♯1"]);
});

test("only spelled sounding pitches in the electric range can be applied", () => {
  expect(parseOpenPitch("C-1")).toEqual({ step: "C", alteration: 0, octave: -1 });
  expect(parseOpenPitch("B#-2")).toEqual({ step: "B", alteration: 1, octave: -2 });
  expect(parseOpenPitch("G6")).toEqual({ step: "G", alteration: 0, octave: 6 });
  for (const invalid of ["", "H2", "E", "Cbb3", "F𝄪1", "Cb-1", "G#6", "C-2", "E2 / B1", "E1.5"]) {
    expect(parseOpenPitch(invalid), invalid).toBeUndefined();
  }
});

test("semitone steps stop at the range limits and start from the spelled input", () => {
  const pitch = (text: string) => {
    const value = parseOpenPitch(text);
    if (!value) throw new Error(`Invalid test pitch ${text}`);
    return value;
  };
  expect(stepOpenPitch(pitch("E2"), -1)).toBe("E♭2");
  expect(stepOpenPitch(pitch("E2"), -1, "sharps")).toBe("D♯2");
  expect(stepOpenPitch(pitch("E♭2"), -1)).toBe("D2");
  expect(stepOpenPitch(pitch("D2"), 1, "flats")).toBe("E♭2");
  expect(stepOpenPitch(pitch("B1"), 1)).toBe("C2");
  expect(stepOpenPitch(pitch("C♯1"), -1, "sharps")).toBe("C1");
  expect(stepOpenPitch(pitch("C1"), -1, "sharps")).toBe("B0");
  expect(stepOpenPitch(pitch("B0"), 1, "sharps")).toBe("C1");
  expect(stepOpenPitch(pitch("C-1"), -1)).toBeUndefined();
  expect(stepOpenPitch(pitch("C-1"), -1, "sharps")).toBeUndefined();
  expect(stepOpenPitch(pitch("G6"), 1)).toBeUndefined();
  expect(stepOpenPitch(pitch("G6"), 1, "flats")).toBeUndefined();
});

test("the starting spelling prefers sharps only when they are the sole accidentals", () => {
  const sharp = parseOpenPitch("F♯1");
  const flat = parseOpenPitch("B♭1");
  const natural = parseOpenPitch("E4");
  expect(tuningAccidentalStyle([natural])).toBe("flats");
  expect(tuningAccidentalStyle([sharp, natural])).toBe("sharps");
  expect(tuningAccidentalStyle([flat, natural])).toBe("flats");
  expect(tuningAccidentalStyle([sharp, flat, natural])).toBe("flats");
});

test("electric preset matching uses ordered spellings and offers Drop D only for six strings", () => {
  const from = (values: readonly string[]) =>
    values.map((text) => {
      const pitch = parseOpenPitch(text);
      if (!pitch) throw new Error(`Invalid test pitch ${text}`);
      return pitch;
    });
  const six = presetTuning(6, "standard");
  expect(currentTuningPreset(from(six))).toBe("standard");
  expect(currentTuningPreset(from(presetTuning(6, "dropD")))).toBe("dropD");
  expect(presetTuning(7, "dropD")).toEqual(presetTuning(7, "standard"));
  expect(currentTuningPreset(from(["E4", "B3", "G3", "D3", "A2", "D2", "B1"]))).toBe("custom");
  expect(currentTuningPreset(from(["E4", "B3", "G3", "D3", "A2", "E2", "B1", "G♭1"]))).toBe("custom");
  expect(currentTuningPreset(from(["E2", ...six.slice(1, -1), "E4"]))).toBe("custom");
});

test("explicit accidental actions respell chromatic pitches without transposing the tuning", () => {
  const sharp = parseOpenPitch("F#1");
  const flat = parseOpenPitch("B♭1");
  const natural = parseOpenPitch("E4");
  const boundary = parseOpenPitch("B#-2");
  if (!sharp || !flat || !natural || !boundary) throw new Error("Missing test pitches.");
  expect(respellOpenPitch(sharp, "flats")).toBe("G♭1");
  expect(respellOpenPitch(flat, "sharps")).toBe("A♯1");
  expect(respellOpenPitch(natural, "flats")).toBeUndefined();
  expect(respellOpenPitch(boundary, "flats")).toBe("C-1");
});
