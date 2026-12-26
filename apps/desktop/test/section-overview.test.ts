import type { ScoreWindow } from "@too-loud/notation-adapter";
import { expect, test } from "vitest";
import { ScoreOverview } from "../src/editor/score-overview.ts";
import type { Overview, OverviewMeasure } from "../src/session/overview.ts";

// A small detailed page and a map with blank bars on either side of its edge.
const header = { session: "s1", revision: "4", measureCount: 20 };
const first = { measure: "m1", number: 1, section: "Intro" };
const score: ScoreWindow = {
  ...header,
  measures: [{ ...first, meter: { beats: 4, unit: 4 } }],
  parts: [{ part: "part", staves: [{ staff: "staff", bars: [] }], instrument: { kind: "pitched" } }],
};
const measures = (): OverviewMeasure[] => [
  { ...first },
  ...Array.from({ length: 19 }, (_, i) => ({ measure: `m${i + 2}`, number: i + 2 })),
];
const reply = (measures: Overview["measures"]): Overview => ({
  ...header,
  measures,
  parts: [{ part: "part", bars: measures.map(() => ({ pitches: 0, percussion: 0, rests: 0 })) }],
});

test("copies exact scalar text, preserves absent fields and revokes disagreement on a newly read page", async () => {
  const section = "🎸".repeat(32);
  const remote = { measure: "m17", number: 17, section };
  const points = measures();
  points[16] = remote;
  points[17] = { measure: "m18", number: 18, section: "\uFEFF<>&" };
  let live = score;
  const channel = new ScoreOverview({ overview: async () => reply(points) }, () => live);
  channel.show(score, 1);
  await expect.poll(() => channel.snapshot()?.status).toBe("ready");
  const receipt = channel.target(score, "staff", { measure: "m17", number: 17 });
  expect(receipt?.measures[16]).not.toBe(remote);
  expect(Object.isFrozen(receipt?.measures[16])).toBe(true);
  remote.section = "Changed outside the channel";
  expect(receipt?.measures[16]?.section).toBe(section);
  expect(receipt?.measures[17]?.section).toBe("\uFEFF<>&");
  expect(receipt?.measures[15]).toEqual({ measure: "m16", number: 16 });
  expect(channel.target(score, "staff", { measure: "forged", number: 17 })).toBe(null);

  live = { ...score, measures: [{ ...remote, meter: { beats: 4, unit: 4 } }] };
  channel.refresh();
  expect(channel.snapshot()).toMatchObject({ status: "error", data: null });
  expect(channel.target(live, "staff", { measure: "m17", number: 17 })).toBe(null);
});

test.each([
  " ",
  "",
  null,
  undefined,
  5,
  "Verse ",
  "\u00a0Verse",
  "First\u0085Second",
  "First\u2028Second",
  "First\u2029Second",
  "\u2067Verse",
  "Verse\u202d",
  "Verse\ud800",
  "🎸".repeat(33),
])("rejects a malformed section %j even outside the detailed overlap", async (section) => {
  const points: unknown[] = measures();
  points[16] = { measure: "m17", number: 17, section };
  const channel = new ScoreOverview({ overview: async () => reply(points as OverviewMeasure[]) }, () => score);
  channel.show(score, 1);
  await expect.poll(() => channel.snapshot()).toMatchObject({ status: "error", data: null });
  expect(channel.target(score, "staff", { measure: "m17", number: 17 })).toBe(null);
});

test.each([{ section: "Other" }, {}])("rejects an overlapping mark changed to %j", async (section) => {
  const points = measures();
  points[0] = { measure: "m1", number: 1, ...section };
  const channel = new ScoreOverview({ overview: async () => reply(points) }, () => score);
  channel.show(score, 1);
  await expect.poll(() => channel.snapshot()).toMatchObject({ status: "error", data: null });
});
