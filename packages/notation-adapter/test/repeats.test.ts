import { describe, expect, test } from "vitest";
import type { ScoreWindow } from "../src/contract.ts";
import { createAlphaTabRenderer, validRepeatProjection, validRepeatSection } from "../src/index.ts";
import { blank, guitar } from "./scores.ts";

const base = guitar(blank(), blank(), blank());
const window: ScoreWindow = {
  ...base,
  measureCount: 22,
  measures: base.measures.map((head) => ({ ...head, number: head.number + 15 })),
};
const counted = { kind: "counted", start: 14, end: 16, times: 3 } as const;
const alternate = { kind: "alternate", start: 17, first: 18, second: 20, last: 22 } as const;

describe("validRepeatProjection", () => {
  test("accepts legacy fields, an eligible linear score and a nonlinear form clipped outside the page", () => {
    expect(validRepeatProjection(window)).toBe(true);
    expect(validRepeatProjection({ ...window, repeatEditing: true })).toBe(true);
    expect(validRepeatProjection({ ...window, nonlinearForm: "other" })).toBe(true);
    expect(validRepeatProjection({ ...window, nonlinearForm: "repeat" })).toBe(true);
    expect(validRepeatProjection({ ...window, nonlinearForm: "repeat", repeatEditing: true })).toBe(true);
    expect(validRepeatProjection({ ...base, nonlinearForm: "repeat" })).toBe(false);
    expect(validRepeatProjection({ ...base, nonlinearForm: "repeat", repeatEditing: true })).toBe(false);
  });

  test("accepts adjacent, complete groups extending past either visible edge even if editing is unavailable", () => {
    expect(validRepeatProjection({ ...window, nonlinearForm: "repeat", repeatSections: [counted, alternate] })).toBe(
      true,
    );
    expect(
      validRepeatProjection({
        ...window,
        nonlinearForm: "repeat",
        repeatSections: [{ kind: "counted", start: 18, end: 18, times: 255 }],
      }),
    ).toBe(true);
  });

  test.each([
    ["explicit undefined sections", { repeatSections: undefined }],
    ["null sections", { repeatSections: null }],
    ["empty sections", { repeatSections: [] }],
    ["wrong container", { repeatSections: { 0: counted, length: 1 } }],
    ["null section", { repeatSections: [null] }],
    ["too many groups", { repeatSections: [counted, counted, counted, counted] }],
    ["left outside", { repeatSections: [{ ...counted, end: 15 }] }],
    ["right outside", { repeatSections: [{ ...counted, start: 19, end: 22 }] }],
    ["unsorted", { repeatSections: [alternate, counted] }],
    ["overlapping", { repeatSections: [{ ...counted, end: 17 }, alternate] }],
    ["duplicate", { repeatSections: [counted, counted] }],
    ["sections without a nonlinear form", { repeatSections: [counted], nonlinearForm: undefined }],
    ["other nonlinear form with sections", { repeatSections: [counted], nonlinearForm: "other" }],
    ["other nonlinear form with editing", { repeatEditing: true, nonlinearForm: "other" }],
    ["unknown nonlinear form", { nonlinearForm: "linear" }],
    ["legacy true nonlinear flag", { nonlinearForm: true }],
    ["false nonlinear flag", { nonlinearForm: false }],
    ["null nonlinear flag", { nonlinearForm: null }],
    ["null eligibility flag", { repeatEditing: null }],
    ["false eligibility flag", { repeatEditing: false }],
  ])("rejects %s", (_, fields) => {
    expect(validRepeatProjection({ ...window, nonlinearForm: "repeat", ...fields } as ScoreWindow)).toBe(false);
  });

  test("the actual renderer refuses malformed repeat ink", async () => {
    const renderer = createAlphaTabRenderer();
    try {
      const score: ScoreWindow = { ...window, repeatSections: [counted] };
      await expect(renderer.layout({ score, width: 800, scale: 1 })).rejects.toThrow("invalid repeat projection");
    } finally {
      renderer.dispose();
    }
  });
});

describe("validRepeatSection", () => {
  test("checks a one-bar group and endings of several measures", () => {
    expect(validRepeatSection({ kind: "counted", start: 1, end: 1, times: 2 }, 22)).toBe(true);
    expect(validRepeatSection(alternate, 22)).toBe(true);
    expect(validRepeatSection(counted, Number.NaN)).toBe(false);
  });

  test.each([
    ["unknown kind", { ...counted, kind: "count" }],
    ["tuple shape", ["counted", 14, 16, 3]],
    ["extra fields", { ...counted, first: 17 }],
    ["text ordinal", { ...counted, start: "14" }],
    ["fractional ordinal", { ...counted, start: 14.5 }],
    ["zero ordinal", { ...counted, start: 0 }],
    ["unsafe ordinal", { ...counted, end: 9007199254740992 }],
    ["out-of-range ordinal", { ...alternate, last: 23 }],
    ["reversed counted bars", { ...counted, end: 13 }],
    ["empty body", { ...alternate, first: 17 }],
    ["empty first ending", { ...alternate, second: 18 }],
    ["empty second ending", { ...alternate, last: 19 }],
    ["one play", { ...counted, times: 1 }],
    ["256 plays", { ...counted, times: 256 }],
    ["fractional plays", { ...counted, times: 2.5 }],
    ["text plays", { ...counted, times: "3" }],
  ])("rejects %s", (_, section) => {
    expect(validRepeatSection(section, 22)).toBe(false);
  });
});
