import { afterEach, describe, expect, it, vi } from "vitest";
import { SavedVersions } from "../src/editor/saved-versions.ts";
import { pitchText } from "../src/editor/words.ts";
import { CallError } from "../src/session/port.ts";
import type {
  ProjectCall,
  SavedVersionCall,
  SavedVersionComparison,
  SavedVersionList,
} from "../src/session/protocol.ts";
import { checkedSavedVersionReply, savedVersionReads } from "../src/session/saved-version-reads.ts";

const target = { session: "original-synthetic-s1", revision: "7" };
const lineage = "6a56941a9e0452809cb213467db3c7f5";
const version = (save: number) => lineage + (save * 2).toString(16).padStart(16, "0");
const entity = (id: number) => id.toString(16).padStart(32, "0");
const request = { ...target, action: "listVersions" } satisfies SavedVersionCall;
const compare = {
  ...target,
  action: "compareVersions",
  head: version(2),
  before: version(1),
  after: version(2),
} satisfies SavedVersionCall;

function page(last: number, after = 0): SavedVersionList {
  const size = Math.min(20, last - after);
  const versions = Array.from({ length: size }, (_, index) => version(after + index + 1));
  return {
    ...target,
    kind: "versions",
    head: last ? version(last) : null,
    cursor: after ? version(after) : null,
    versions,
    nextCursor: last > after + size ? version(after + size) : null,
  };
}

const empty = { added: 0, removed: 0, changed: 0, omitted: 0, sample: [] };
const facts = {
  part: entity(1),
  staff: entity(2),
  measure: entity(3),
  bar: 2,
  voice: 1,
  onset: "1/2",
  value: { base: "eighth", dots: 1, tuplet: { actual: 3, normal: 2 } },
  event: entity(4),
  written: { step: "E", alteration: 0, octave: 5 },
  writtenOverride: null,
  stop: { string: 1, fret: 0 },
  midi: 64,
} as const;
const changed = {
  ...facts,
  written: { step: "F", alteration: 1, octave: 5 },
  stop: { string: 1, fret: 2 },
  midi: 66,
} as const;
const note = { id: entity(5), before: facts, after: changed };
const diff = {
  ...target,
  kind: "versionComparison",
  head: version(2),
  before: version(1),
  after: version(2),
  unchanged: false,
  notes: { ...empty, changed: 1, sample: [note] },
  events: empty,
  scoreChanged: true,
  timelineChanged: false,
  mediaChanged: false,
  songMetadataChanged: false,
} satisfies SavedVersionComparison;

function controlledPort() {
  const ledger: { call: ProjectCall; resolve: (value: never) => void; reject: (error: Error) => void }[] = [];
  const port = {
    project: (call: ProjectCall) => new Promise<never>((resolve, reject) => ledger.push({ call, resolve, reject })),
  };
  return {
    port,
    calls: () => ledger.map(({ call }) => call),
    respond: (index: number, reply: unknown) => ledger[index]?.resolve(reply as never),
    fail: (index: number, error: Error) => ledger[index]?.reject(error),
    reads: savedVersionReads(port),
  };
}

afterEach(() => vi.useRealTimers());

describe("saved version replies", () => {
  it("keeps changed transition pairs with truthful omissions and rejects ambiguous or incoherent records", () => {
    const row = { from: entity(5), to: entity(6), before: "shiftSlide", after: "legatoSlide" };
    const envelope = { ...empty, changed: 1, sample: [row] };
    const reply = { ...diff, notes: empty, transitions: envelope };
    expect(checkedSavedVersionReply(compare, reply)).toMatchObject({
      notes: empty,
      events: empty,
      transitions: envelope,
      scoreChanged: true,
    });
    const bounded = Array.from({ length: 32 }, (_, index) => ({ ...row, from: entity(index + 16) }));
    expect(
      checkedSavedVersionReply(compare, {
        ...reply,
        transitions: { ...empty, changed: 33, omitted: 1, sample: bounded },
      }),
    ).toMatchObject({ transitions: { omitted: 1 } });
    for (const transitions of [
      null,
      empty,
      { ...envelope, changed: 0 },
      { ...envelope, changed: 2 },
      { ...envelope, omitted: 1 },
      { ...envelope, added: 1, changed: 0 },
      { ...envelope, sample: [{ ...row, from: row.to }] },
      { ...envelope, sample: [{ ...row, from: "s1n5" }] },
      { ...envelope, sample: [{ ...row, after: "off" }] },
      { ...envelope, sample: [{ ...row, after: row.before }] },
      { ...envelope, sample: [{ ...row, before: null, after: null }] },
      { ...envelope, sample: [{ ...row, note: row.from }] },
      { ...envelope, changed: 2, sample: [row, row] },
      { ...envelope, changed: 2, sample: [{ ...row, to: entity(7) }, row] },
      { ...envelope, changed: 2, sample: [{ ...row, from: entity(7) }, row] },
    ]) {
      expect(checkedSavedVersionReply(compare, { ...reply, transitions })).toBeNull();
    }
    expect(checkedSavedVersionReply(compare, { ...reply, scoreChanged: false })).toBeNull();
    expect(checkedSavedVersionReply(compare, { ...reply, unchanged: true })).toBeNull();
  });

  it("keeps historical positions, frets, written pitch and sounding MIDI in the ordered pair", () => {
    const result = checkedSavedVersionReply(compare, diff);
    if (result?.kind !== "versionComparison") throw new Error("comparison was rejected");
    expect(
      result.notes.sample.flatMap(({ before, after }) =>
        [before, after].map(
          (side) =>
            side && [
              side.bar,
              side.voice,
              side.onset,
              side.stop?.fret,
              side.written && pitchText(side.written),
              side.midi,
            ],
        ),
      ),
    ).toEqual([
      [2, 1, "1/2", 0, "E5", 64],
      [2, 1, "1/2", 2, "F♯5", 66],
    ]);
    const reversed = { ...compare, before: compare.after, after: compare.before };
    expect(checkedSavedVersionReply(reversed, diff)).toBeNull();
    expect(
      checkedSavedVersionReply(reversed, {
        ...diff,
        before: reversed.before,
        after: reversed.after,
        notes: { ...diff.notes, sample: [{ ...note, before: changed, after: facts }] },
      }),
    ).toMatchObject({ notes: { sample: [{ before: { midi: 66 }, after: { midi: 64 } }] } });
  });

  it("keeps structural changes with zero ordinary rows and checks equality against every flag and count", () => {
    const structure = { ...diff, notes: empty };
    expect(checkedSavedVersionReply(compare, structure)).toMatchObject({ unchanged: false, scoreChanged: true });
    expect(checkedSavedVersionReply(compare, { ...structure, unchanged: true })).toBeNull();
    const equal = { ...structure, unchanged: true, scoreChanged: false };
    const repeated = { ...compare, before: compare.after };
    expect(checkedSavedVersionReply(repeated, { ...equal, before: repeated.before })).toMatchObject({
      unchanged: true,
    });
    expect(checkedSavedVersionReply(repeated, { ...structure, before: repeated.before })).toBeNull();
    for (const flag of ["timelineChanged", "mediaChanged", "songMetadataChanged"]) {
      expect(checkedSavedVersionReply(compare, { ...equal, [flag]: true })).toBeNull();
    }
    expect(checkedSavedVersionReply(compare, { ...equal, notes: diff.notes })).toBeNull();
  });

  it("rejects malformed, unordered and oversized detail, but keeps truthful omissions and richer facts", () => {
    const tooMany = Array.from({ length: 33 }, (_, index) => ({ ...note, id: entity(index + 5) }));
    const bounded = tooMany.slice(0, 32);
    expect(
      checkedSavedVersionReply(compare, {
        ...diff,
        notes: { ...empty, changed: 33, omitted: 1, sample: bounded },
        events: {
          ...empty,
          added: 1,
          sample: [{ id: entity(10), before: null, after: { ...eventFacts, noteCount: 0 } }],
        },
      }),
    ).toMatchObject({ notes: { omitted: 1 } });
    for (const notes of [
      { ...diff.notes, changed: 1_048_577 },
      { ...diff.notes, changed: 33, sample: tooMany },
      { ...diff.notes, changed: 2, omitted: 1 },
      { ...diff.notes, added: 1, changed: 0 },
      { ...diff.notes, changed: 2, sample: [note, note] },
      { ...diff.notes, sample: [{ ...note, id: entity(0) }] },
      { ...diff.notes, sample: [{ ...note, before: null, after: null }] },
    ]) {
      expect(checkedSavedVersionReply(compare, { ...diff, notes })).toBeNull();
    }
    for (const bad of [
      { voice: 0 },
      { bar: 0 },
      { measure: "current bar" },
      { onset: "1/0" },
      { midi: 128 },
      { written: { ...facts.written, alteration: 3 } },
      { writtenOverride: { ...facts.written, octave: 100 } },
      { stop: { string: 0, fret: 2 } },
      { value: { ...facts.value, tuplet: { actual: 3, normal: 3 } } },
    ]) {
      expect(
        checkedSavedVersionReply(compare, {
          ...diff,
          notes: { ...diff.notes, sample: [{ ...note, after: { ...changed, ...bad } }] },
        }),
      ).toBeNull();
    }
  });

  it("accepts absent and marked event details and rejects an invalid or stray optional field", () => {
    const plain = { ...eventFacts, noteCount: 2 };
    const marked = { ...plain, tremoloBarVibrato: "wide" };
    const withEvent = (after: object) => ({
      ...diff,
      notes: empty,
      events: { ...empty, changed: 1, sample: [{ id: entity(10), before: plain, after }] },
    });
    expect(checkedSavedVersionReply(compare, withEvent(marked))).toMatchObject({
      events: { sample: [{ before: plain, after: marked }] },
    });
    for (const invalid of [
      { ...plain, gesture: "wide" },
      { ...marked, gesture: "wide" },
      { ...marked, noteCount: 0 },
      ...[null, undefined, "off", "Wide", false, 1].map((tremoloBarVibrato) => ({ ...plain, tremoloBarVibrato })),
    ]) {
      expect(checkedSavedVersionReply(compare, withEvent(invalid))).toBeNull();
    }
  });

  it("accepts pick direction in saved event facts, independently of tremolo-bar vibrato", () => {
    const up = { ...eventFacts, noteCount: 2, pickStroke: "up" };
    const down = { ...up, pickStroke: "down", tremoloBarVibrato: "wide" };
    const withEvent = (after: object) => ({
      ...diff,
      notes: empty,
      events: { ...empty, changed: 1, sample: [{ id: entity(10), before: up, after }] },
    });
    expect(checkedSavedVersionReply(compare, withEvent(down))).toMatchObject({
      events: { sample: [{ before: up, after: down }] },
    });
    for (const invalid of [
      { ...down, noteCount: 0 },
      { ...down, extra: true },
      { ...down, tremoloBarVibrato: null },
      ...[null, undefined, "none", "Up", true, 1, ["up"]].map((pickStroke) => ({ ...down, pickStroke })),
    ]) {
      expect(checkedSavedVersionReply(compare, withEvent(invalid))).toBeNull();
    }
    expect(
      checkedSavedVersionReply(compare, {
        ...diff,
        notes: { ...diff.notes, sample: [{ ...note, after: { ...changed, pickStroke: "down" } }] },
      }),
    ).toBeNull();
  });

  it("only accepts literal beat text on saved event facts with notes", () => {
    const before = { ...eventFacts, noteCount: 1, beatText: "grad", pickStroke: "up", tremoloBarVibrato: "wide" };
    const after = { ...before, beatText: 'Café & "e\u0301"  go' };
    const withEvent = (after: object) => ({
      ...diff,
      notes: empty,
      events: { ...empty, changed: 1, sample: [{ id: entity(10), before, after }] },
    });
    expect(checkedSavedVersionReply(compare, withEvent(after))).toMatchObject({
      events: { sample: [{ before, after }] },
    });
    for (const invalid of [
      { ...after, noteCount: 0 },
      { ...after, annotation: "grad" },
      Object.assign(Object.create({ beatText: "grad" }), eventFacts),
      ...[null, undefined, [], false, "", "🎵".repeat(33), " word", "a\u2066b", "Hi<"].map((beatText) => ({
        ...after,
        beatText,
      })),
    ]) {
      expect(checkedSavedVersionReply(compare, withEvent(invalid))).toBeNull();
    }
    expect(
      checkedSavedVersionReply(compare, {
        ...diff,
        notes: { ...diff.notes, sample: [{ ...note, after: { ...changed, beatText: "grad" } }] },
      }),
    ).toBeNull();
  });

  it("requires a real first, continuation and terminal page with an unchanged head at the same revision", () => {
    expect(checkedSavedVersionReply(request, page(0))).toEqual(page(0));
    expect(checkedSavedVersionReply(request, page(1))).toEqual(page(1));
    expect(checkedSavedVersionReply(request, page(23))).toEqual(page(23));
    const continuation = { ...request, cursor: version(20), head: version(23) };
    expect(checkedSavedVersionReply(continuation, page(23, 20))).toEqual(page(23, 20));
    expect(checkedSavedVersionReply({ ...continuation, cursor: version(23) }, page(23, 23))).toEqual(page(23, 23));
    expect(checkedSavedVersionReply(continuation, page(24, 20))).toBeNull();
    expect(checkedSavedVersionReply(compare, { ...diff, head: version(3) })).toBeNull();
    for (const invalid of [
      { ...page(23), session: "other-session" },
      { ...page(23), revision: "07" },
      { ...page(23), cursor: version(7) },
      { ...page(23), versions: page(23).versions.slice(1) },
      { ...page(23), nextCursor: null },
      { ...page(23), versions: [...page(23).versions].reverse() },
      { ...page(2), versions: [version(1).toUpperCase(), version(2)] },
      { ...page(2), versions: ["0".repeat(32) + version(1).slice(32), version(2)] },
      { ...page(2), versions: [lineage + "0".repeat(16), version(2)] },
      { ...page(2), versions: ["f".repeat(32) + version(1).slice(32), version(2)] },
      { ...page(2), versions: [] },
    ]) {
      expect(checkedSavedVersionReply(request, invalid)).toBeNull();
    }
  });
});

const { staff, measure, bar, voice, onset, value } = facts;
const eventFacts = { staff, measure, bar, voice, onset, value };

describe("one history read per window", () => {
  it("retires a closed panel and coalesces the waiting slot across rapid selection and tab changes", async () => {
    const { port, reads, calls, respond } = controlledPort();
    expect(savedVersionReads(port)).toBe(reads);
    const shot = new AbortController();
    const first = reads.read(request, shot.signal, () => true);
    let epoch = 0;
    const stale = reads.read(compare, new AbortController().signal, () => epoch === 0);
    const reversed = { ...compare, before: compare.after, after: compare.before };
    const superseded = reads.read(reversed, new AbortController().signal, () => epoch === 0);
    const finalShot = new AbortController();
    const final = reads.read(reversed, finalShot.signal, () => epoch === 2);
    // Activation A → B → A still creates a new ownership epoch.
    epoch = 2;
    const newest = reads.read(reversed, finalShot.signal, () => epoch === 2);
    shot.abort();
    await expect(first).resolves.toMatchObject({ kind: "retired" });
    await expect(stale).resolves.toMatchObject({ kind: "retired" });
    await expect(superseded).resolves.toMatchObject({ kind: "retired" });
    await expect(final).resolves.toMatchObject({ kind: "retired" });
    expect(calls()).toEqual([request]);
    respond(0, page(2));
    await Promise.resolve();
    expect(calls()).toEqual([request, reversed]);
    respond(1, { ...diff, before: reversed.before, after: reversed.after });
    await expect(newest).resolves.toMatchObject({ kind: "versionComparison", before: reversed.before });
  });

  it("removes a cancelled pending request immediately and checks authority again before dispatch", async () => {
    const { reads, calls, respond } = controlledPort();
    const running = reads.read(request, new AbortController().signal, () => true);
    const pending = new AbortController();
    const retired = reads.read(compare, pending.signal, () => true);
    pending.abort();
    let active = true;
    const switched = reads.read(request, new AbortController().signal, () => active);
    active = false;
    respond(0, page(2));
    await expect(running).resolves.toMatchObject({ kind: "retired" });
    await expect(retired).resolves.toMatchObject({ kind: "retired" });
    await expect(switched).resolves.toMatchObject({ kind: "retired" });
    expect(calls()).toEqual([request]);
  });

  it("times out locally and reserves the actual slot until the transport settles", async () => {
    vi.useFakeTimers();
    const { reads, calls, respond } = controlledPort();
    const signal = new AbortController().signal;
    const held = reads.read(request, signal, () => true);
    await vi.advanceTimersByTimeAsync(5000);
    await expect(held).resolves.toMatchObject({ kind: "error", message: expect.stringMatching(/in time/) });
    const waiting = reads.read(compare, signal, () => true);
    await vi.advanceTimersByTimeAsync(5000);
    await expect(waiting).resolves.toMatchObject({ kind: "error", message: expect.stringMatching(/in time/) });
    const latest = reads.read(request, signal, () => true);
    expect(calls()).toEqual([request]);
    respond(0, page(2));
    await Promise.resolve();
    expect(calls()).toEqual([request, request]);
    respond(1, page(1));
    await expect(latest).resolves.toEqual(page(1));
  });

  it("rejects a reply whose local validation finishes outside the read deadline", async () => {
    const { reads, respond } = controlledPort();
    const clock = vi.spyOn(performance, "now").mockReturnValue(0);
    try {
      const reading = reads.read(compare, new AbortController().signal, () => true);
      respond(0, {
        ...diff,
        get notes() {
          clock.mockReturnValue(5001);
          return diff.notes;
        },
      });
      await expect(reading).resolves.toMatchObject({ kind: "error", message: expect.stringMatching(/in time/) });
    } finally {
      clock.mockRestore();
    }
  });

  it("checks live ownership before publication and sanitizes fixed host refusals", async () => {
    const { reads, respond, fail } = controlledPort();
    let active = true;
    const signal = new AbortController().signal;
    const stale = reads.read(request, signal, () => active);
    active = false;
    respond(0, page(2));
    await expect(stale).resolves.toMatchObject({ kind: "retired" });
    active = true;
    const cases = [
      ["unknownSavedVersion", /unavailable/],
      ["savedHistoryReadFailed", /could not be read/],
      ["savedHistoryMediaUnsupported", /original media/],
      ["savedComparisonTooLarge", /limit/],
      ["badSavedVersion", /invalid/],
      ["savedHistoryRecoveryPending", /recovery/],
      ["savedHistoryUnavailable", /managed project/],
    ] as const;
    for (const [index, [reason, message]] of cases.entries()) {
      const reading = reads.read(compare, signal, () => active);
      fail(index + 1, new CallError(reason, "untrusted diagnostic"));
      await expect(reading).resolves.toMatchObject({ kind: "error", message: expect.stringMatching(message) });
    }
    const malformed = reads.read(compare, signal, () => active);
    respond(cases.length + 1, null);
    await expect(malformed).resolves.toMatchObject({ kind: "error" });
  });

  it("distinguishes known comparison limits and keeps other diagnostics private", async () => {
    const { reads, fail } = controlledPort();
    const signal = new AbortController().signal;
    const input = "These Saves exceed the 2 MiB combined stored snapshot limit for comparison.";
    const reply = "The comparison detail exceeds the 64 KiB local reply limit.";
    const fallback = "These Saves exceed the local score comparison limit.";
    const cases = [
      [input, input],
      [reply, reply],
      [`${input} extra`, fallback],
    ] as const;
    for (const [index, [detail, message]] of cases.entries()) {
      const reading = reads.read(compare, signal, () => true);
      fail(index, new CallError("savedComparisonTooLarge", detail));
      await expect(reading).resolves.toEqual({ kind: "error", message });
    }
  });
});

async function evictedHistory() {
  const total = 443;
  const calls: ProjectCall[] = [];
  let delay = 0;
  let head = total;
  const port = {
    project: async (call: ProjectCall) => {
      calls.push(call);
      if (call.action !== "listVersions") throw new Error("unexpected write or comparison");
      const after = call.cursor ? Number.parseInt(call.cursor.slice(32), 16) / 2 : 0;
      const responseHead = head;
      if (delay) await new Promise<void>((resolve) => setTimeout(resolve, delay));
      if (call.head && call.head !== version(responseHead)) throw new CallError("staleSavedHead", "host");
      return page(responseHead, after);
    },
  };
  const model = new SavedVersions(savedVersionReads(port), target, () => true);
  await model.refresh();
  model.select("before", version(1));
  for (let index = 0; index < 22; index += 1) await model.navigate(1);
  expect(model.state()).toMatchObject({
    pageNumber: 23,
    page: { versions: [version(441), version(442), version(443)], nextCursor: null },
    before: { id: version(1), number: 1 },
  });
  model.select("after", version(443));
  expect(calls).toHaveLength(23);
  for (let index = 0; index < 19; index += 1) await model.navigate(-1);
  expect(model.state().pageNumber).toBe(4);
  expect(calls).toHaveLength(42);
  return {
    model,
    total,
    calls,
    delays: (ms: number) => {
      delay = ms;
    },
    setHead: (lastSave: number) => {
      head = lastSave;
    },
  };
}

describe("saved version panel state", () => {
  it("keeps a selected cross-page pair, actual route order and stable labels when navigating back", async () => {
    const { reads, calls, respond } = controlledPort();
    const model = new SavedVersions(reads, target, () => true);
    const first = model.refresh();
    respond(0, page(23));
    await first;
    expect(model.state().pageNumber).toBe(1);
    model.select("before", version(2));
    const later = model.navigate(1);
    expect(calls()[1]).toEqual({ ...request, cursor: version(20), head: version(23) });
    respond(1, page(23, 20));
    await later;
    expect(model.state()).toMatchObject({ pageNumber: 2, before: { id: version(2), number: 2 } });
    model.select("after", version(23));
    expect(model.state()).toMatchObject({ after: { id: version(23), number: 23 } });
    const read = model.compare();
    expect(calls()[2]).toEqual({ ...compare, before: version(2), after: version(23), head: version(23) });
    respond(2, { ...diff, before: version(2), after: version(23), head: version(23) });
    await read;
    expect(model.state().comparison?.notes.changed).toBe(1);
    const earlier = model.navigate(-1);
    expect(calls()[3]).toEqual(request);
    respond(3, page(23));
    await earlier;
    expect(model.state()).toMatchObject({ pageNumber: 1, after: { id: version(23), number: 23 } });
    expect(calls().every(({ action }) => action === "listVersions" || action === "compareVersions")).toBe(true);
  });

  it("recovers an evicted earlier checkpoint without accumulating historical pages", async () => {
    const { model, calls, total } = await evictedHistory();
    await model.navigate(-1);
    expect(calls.slice(42)).toEqual([
      request,
      { ...request, cursor: version(20), head: version(total) },
      { ...request, cursor: version(40), head: version(total) },
    ]);
    expect(model.state()).toMatchObject({
      pageNumber: 3,
      after: { id: version(443), number: 443 },
    });
    expect(model.state().page?.versions[0]).toBe(version(41));
  });

  it("bounds an evicted cursor walk by one deadline and retires its late second page", async () => {
    vi.useFakeTimers();
    const { model, calls, total, delays } = await evictedHistory();
    const priorPage = model.state().page;
    delays(4000);
    const attempt = model.navigate(-1);
    await vi.advanceTimersByTimeAsync(5000);
    const atDeadline = model.state();
    await vi.advanceTimersByTimeAsync(6000);
    expect(model.state().loading).toBeNull();
    expect(atDeadline).toMatchObject({
      pageNumber: 4,
      before: { id: version(1), number: 1 },
      after: { id: version(443), number: 443 },
      loading: null,
      error: expect.stringMatching(/in time/),
    });
    expect(atDeadline.page).toBe(priorPage);
    expect(model.state()).toBe(atDeadline);
    expect(calls.slice(42)).toEqual([request, { ...request, cursor: version(20), head: version(total) }]);
    await attempt;
    expect(vi.getTimerCount()).toBe(0);
  });

  it("queues a fresh retry behind the late read and uses the validated earlier checkpoint", async () => {
    vi.useFakeTimers();
    const { model, calls, total, delays } = await evictedHistory();
    delays(4000);
    const attempt = model.navigate(-1);
    await vi.advanceTimersByTimeAsync(5000);
    await attempt;
    delays(500);
    const retry = model.navigate(-1);
    await vi.advanceTimersByTimeAsync(2999);
    expect(calls).toHaveLength(44);
    await vi.advanceTimersByTimeAsync(1);
    expect(calls[44]).toEqual({ ...request, cursor: version(20), head: version(total) });
    await vi.advanceTimersByTimeAsync(1000);
    await retry;
    expect(calls[45]).toEqual({ ...request, cursor: version(40), head: version(total) });
    expect(model.state()).toMatchObject({ pageNumber: 3, loading: null, error: null });
    expect(model.state().page?.head).toBe(version(total));
    expect(vi.getTimerCount()).toBe(0);
  });

  it("rejects a head change during earlier-page reconstruction at the same working revision", async () => {
    vi.useFakeTimers();
    const { model, calls, total, delays, setHead } = await evictedHistory();
    delays(100);
    const attempt = model.navigate(-1);
    setHead(total + 1);
    await vi.advanceTimersByTimeAsync(200);
    await attempt;
    expect(calls.slice(42)).toEqual([request, { ...request, cursor: version(20), head: version(total) }]);
    expect(model.state()).toMatchObject({
      page: null,
      before: null,
      after: null,
      loading: null,
      error: expect.stringMatching(/latest Save changed/),
    });
  });

  it("does not revive a logically closed panel through a same-session activation", async () => {
    const { reads, calls, respond } = controlledPort();
    let activation = 1;
    const old = new SavedVersions(reads, target, () => activation === 1);
    const held = old.refresh();
    activation = 2;
    old.cancel();
    activation = 3;
    const reopened = new SavedVersions(reads, target, () => activation === 3);
    const current = reopened.refresh();
    expect(calls()).toEqual([request]);
    respond(0, page(2));
    await held;
    expect(old.state().page).toBeNull();
    expect(calls()).toEqual([request, request]);
    respond(1, page(3));
    await current;
    expect(reopened.state().page?.head).toBe(version(3));
  });

  it("drops a late deselected pair and invalidates the page on a replacement head", async () => {
    const { reads, calls, respond, fail } = controlledPort();
    const model = new SavedVersions(reads, target, () => true);
    const initial = model.refresh();
    respond(0, page(2));
    await initial;
    model.select("before", version(1));
    model.select("after", version(2));
    const old = model.compare();
    model.select("before", version(2));
    const newPair = model.compare();
    respond(1, diff);
    await old;
    expect(model.state().comparison).toBeNull();
    expect(calls()[2]).toEqual({ ...compare, before: version(2) });
    fail(2, new CallError("staleSavedHead", "untrusted"));
    await newPair;
    expect(model.state()).toMatchObject({
      page: null,
      before: null,
      after: null,
      error: expect.stringMatching(/latest Save changed/),
    });
    const refresh = model.refresh();
    respond(3, page(3));
    await refresh;
    expect(model.state().page?.head).toBe(version(3));
  });
});

describe("selected Restore confirmation", () => {
  it("uses only an explicit Before selection, including the latest Save from another page", async () => {
    const { reads, calls, respond } = controlledPort();
    const model = new SavedVersions(reads, target, () => true);
    const first = model.refresh();
    expect(model.restoreSelection()).toBeNull();
    respond(0, page(23));
    await first;
    model.select("after", version(3));
    expect(model.restoreSelection()).toBeNull();
    const later = model.navigate(1);
    respond(1, page(23, 20));
    await later;
    model.select("before", version(23));
    const earlier = model.navigate(-1);
    expect(model.restoreSelection()).toBeNull();
    respond(2, page(23));
    await earlier;

    const chosen = model.restoreSelection();
    expect(chosen).toEqual({ ...target, source: { id: version(23), number: 23 }, head: version(23) });
    if (!chosen) throw new Error("Missing Restore selection.");
    const confirm = model.prepareRestore(chosen);
    const accept = vi.fn();
    expect(confirm?.current()).toBe(true);
    expect(accept).not.toHaveBeenCalled();
    confirm?.confirm(accept);
    confirm?.confirm(accept);
    expect(accept).toHaveBeenCalledExactlyOnceWith(chosen);
    expect(calls().map(({ action }) => action)).toEqual(["listVersions", "listVersions", "listVersions"]);
  });

  it("cannot confirm after Cancel, reselection, a new head, or owner retirement", async () => {
    const { reads, calls, respond } = controlledPort();
    let owns = true;
    const model = new SavedVersions(reads, target, () => owns);
    const initial = model.refresh();
    respond(0, page(2));
    await initial;
    const prepare = () => {
      const chosen = model.restoreSelection();
      if (!chosen) throw new Error("Missing Restore selection.");
      const confirm = model.prepareRestore(chosen);
      if (!confirm) throw new Error("Missing Restore confirmation.");
      return confirm;
    };
    model.select("before", version(1));
    const accept = vi.fn();
    const cancelled = prepare();
    cancelled.cancel();
    cancelled.confirm(accept);
    const changed = prepare();
    model.select("before", version(2));
    model.select("before", version(1));
    expect(changed.current()).toBe(false);
    changed.confirm(accept);

    const stale = prepare();
    const refresh = model.refresh();
    respond(1, page(3));
    await refresh;
    model.select("before", version(1));
    expect(stale.current()).toBe(false);
    stale.confirm(accept);
    const retired = prepare();
    owns = false;
    expect(retired.current()).toBe(false);
    retired.confirm(accept);
    expect(accept).not.toHaveBeenCalled();
    expect(calls()).toEqual([request, request]);
  });
});
