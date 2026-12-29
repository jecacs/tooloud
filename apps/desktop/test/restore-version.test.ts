import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Editor, openingPage, selectedNote, validDocumentPage } from "../src/editor/editor.ts";
import { checkedRestoreReply, PendingRestore, restoreVersionCall } from "../src/editor/restore-version.ts";
import { SavedVersions } from "../src/editor/saved-versions.ts";
import { CallError } from "../src/session/port.ts";
import type {
  Action,
  Page,
  ProjectResult,
  RestoreVersionCall,
  RestoreVersionResult,
  Submitted,
} from "../src/session/protocol.ts";
import { PROJECT_REPLY_MS } from "../src/session/protocol.ts";
import { savedVersionReads } from "../src/session/saved-version-reads.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";
import { deferred, enterFret, operation, requestFor, startManagedRust, state } from "./guitar-test.ts";

const source = "6a56941a9e0452809cb213467db3c7f50000000000000002";
const head = "6a56941a9e0452809cb213467db3c7f50000000000000004";
const selection = { session: "s1", revision: "7", source: { id: source, number: 1 }, head };
const id = "1";
const restore = "00000000000000000000000000000068";
const prior = "00000000000000000000000000000067";
const undo = "00000000000000000000000000000069";
const step = { base: "quarter", dots: 0, tuplet: null } as const;
const pageRequest = { first: 1, count: 16, staff: "s1f2", voice: 2, caret: { measure: "s1m1", onset: "0" }, step };
const request = restoreVersionCall(selection, id, restore, pageRequest);
const opening = { tabbed: true, lastOperation: prior } as const;

const activeBar = {
  measure: "s1m1",
  clef: "treble",
  writtenKey: 0,
  ladder: [],
  voices: [{ voice: 1, cells: [{ kind: "space", onset: "0", value: step }] }],
} as const;

const restoredPage: Page = {
  score: {
    session: "s1",
    revision: "8",
    measureCount: 1,
    measures: [{ measure: "s1m1", number: 1, meter: null }],
    parts: [
      {
        part: "s1p1",
        instrument: { kind: "pitched" },
        staves: [{ staff: "s1f1", bars: [activeBar] }],
      },
    ],
  },
  staff: "s1f1",
  voice: 1,
  caret: 0,
  stops: [{ measure: "s1m1", number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: null }],
  tabbed: true,
  scratchDirty: false,
  project: { id, dirty: true },
  lastOperation: restore,
  canUndo: true,
  canRedo: false,
};

const edited: RestoreVersionResult = {
  kind: "restored",
  session: "s1",
  id,
  source,
  head,
  reply: {
    result: "done",
    operation: restore,
    revision: "8",
    change: { kind: "edited", transaction: "s1t8", notes: [], events: [] },
  },
  page: restoredPage,
};

function replayWithEmptyPart(): RestoreVersionResult {
  return {
    ...edited,
    page: {
      ...restoredPage,
      score: {
        ...restoredPage.score,
        revision: "9",
        parts: [...restoredPage.score.parts, { part: "s1p2", instrument: { kind: "pitched" }, staves: [] }],
      },
      lastOperation: undo,
      canRedo: true,
    },
  };
}

function visibleProjection() {
  const pitch = { step: "E", octave: 4, alteration: 0 } as const;
  const note = {
    note: "s1n1",
    written: pitch,
    sounding: pitch,
    midi: 64,
    stop: null,
    percussion: null,
    diagnostics: [],
  };
  const cell = { kind: "notes", event: "s1e1", onset: "0", notes: [note], value: step } as const;
  const cell2 = {
    kind: "rest",
    event: "s1e2",
    onset: "0",
    value: { ...step, tuplet: { actual: 3, normal: 2 } },
  } as const;
  const secondary = { voice: 2, cells: [cell2] };
  const bar = {
    ...activeBar,
    ladder: [{ pitch, place: 0 }],
    dynamics: [{ onset: "0", voice: null, level: "mf" }] as const,
    voices: [{ voice: 1, cells: [cell] }, secondary],
  };
  const staff = { staff: "s1f1", bars: [bar] };
  const instrument = { kind: "pitched" } as const;
  const part = { part: "s1p1", instrument, staves: [staff] };
  const barHead = { measure: "s1m1", number: 1, meter: { beats: 4, unit: 4 } };
  const result: RestoreVersionResult = {
    ...edited,
    page: {
      ...restoredPage,
      score: { ...restoredPage.score, parts: [part], measures: [barHead] },
      stops: [{ measure: "s1m1", number: 1, onset: "0", beat: "1", cell: 0, within: 0, event: cell.event }],
    },
  };
  return { result, part, staff, bar, barHead, secondary, cell2, cell, note, pitch };
}

type Projection = ReturnType<typeof visibleProjection>;
const malformedProjection: readonly [string, (fixture: Projection) => void][] = [
  ["notes array", ({ cell }) => Reflect.deleteProperty(cell, "notes")],
  ["note entry", ({ cell }) => Object.assign(cell, { notes: [null] })],
  ["note diagnostics", ({ note }) => Reflect.deleteProperty(note, "diagnostics")],
  ["note pitch", ({ note }) => Object.assign(note, { written: { step: "?" } })],
  ["written value", ({ cell }) => Reflect.deleteProperty(cell, "value")],
  ["active instrument", ({ part }) => Reflect.deleteProperty(part, "instrument")],
  ["fretted string entry", ({ part }) => Object.assign(part, { instrument: { kind: "fretted", strings: [null] } })],
  ["staff bars", ({ staff, bar }) => Object.assign(staff, { bars: [bar, null] })],
  ["secondary voice", ({ secondary }) => Object.assign(secondary, { cells: null })],
  ["secondary cell", ({ cell2 }) => Object.assign(cell2, { value: null })],
  ["bar meter", ({ barHead }) => Object.assign(barHead, { meter: { beats: 4, unit: 0 } })],
  ["ladder pitch", ({ bar }) => Object.assign(bar, { ladder: [{ place: 0, pitch: null }] })],
  ["optional dynamics", ({ bar }) => Object.assign(bar, { dynamics: [null] })],
];

const checked = (received: unknown) =>
  checkedRestoreReply(request, opening, received as ProjectResult, validDocumentPage);

function frettedProjection() {
  const fixture = visibleProjection();
  const { part, note, pitch } = fixture;
  Object.assign(part, {
    instrument: { kind: "fretted", strings: [{ string: 1, open: pitch, midi: 64 }], capo: 0, highestFret: 24 },
  });
  Object.assign(note, { stop: { string: 1, fret: 0 } });
  return fixture;
}

function marked() {
  const fixture = frettedProjection();
  const { note, cell, bar } = fixture;
  const target = {
    ...note,
    note: "s1n2",
    written: { step: "G", octave: 4, alteration: 0 },
    sounding: { step: "G", octave: 4, alteration: 0 },
    midi: 67,
    stop: { string: 1, fret: 3 },
    transitionFrom: { note: note.note, kind: "hammerOn" },
  };
  Object.assign(note, {
    transitionTo: { note: target.note, kind: "hammerOn" },
    transitionCandidate: { note: target.note, ascending: true },
  });
  const destination = { ...cell, event: "s1e3", onset: "1", notes: [target] };
  Object.assign(bar, { voices: [{ voice: 1, cells: [cell, destination] }, fixture.secondary] });
  return { ...fixture, target, destination };
}

it("restores reciprocal fretted pairs and rejects malformed or misattributed transition endpoints", () => {
  expect(checked(marked().result)).not.toBeNull();
  const tuplet = marked();
  Object.assign(tuplet.cell, { value: { ...step, dots: 1, tuplet: { actual: 3, normal: 4 } } });
  Object.assign(tuplet.destination, { onset: "2" });
  expect(checked(tuplet.result)).not.toBeNull();

  const invalidCases: Array<(fixture: ReturnType<typeof marked>) => unknown> = [
    ({ note }) => Object.assign(note, { transitionTo: null }),
    ({ destination }) => Object.assign(destination, { onset: "2" }),
    ({ destination, note, target }) => {
      Object.assign(destination, { onset: "2" });
      Reflect.deleteProperty(note, "transitionTo");
      Reflect.deleteProperty(target, "transitionFrom");
    },
    ({ destination }) => Object.assign(destination, { onset: "1/0" }),
    ({ note, target }) => Object.assign(note, { transitionTo: { note: target.note, kind: "off" } }),
    ({ note, target }) => Object.assign(note, { transitionCandidate: { note: target.note, ascending: false } }),
    ({ note, target }) =>
      Object.assign(note, { transitionCandidate: { note: target.note, ascending: true, extra: true } }),
    ({ target }) => Reflect.deleteProperty(target, "transitionFrom"),
    ({ note, target }) => Object.assign(target, { transitionFrom: { note: note.note, kind: "legatoSlide" } }),
    ({ note, target }) => Object.assign(target, { note: note.note }),
    ({ cell, destination, bar, secondary }) =>
      Object.assign(bar, {
        voices: [
          { voice: 1, cells: [cell] },
          { ...secondary, cells: [destination] },
        ],
      }),
  ];
  for (const change of invalidCases) {
    const fixture = marked();
    change(fixture);
    expect(checked(fixture.result)).toBeNull();
  }
});

it("restores an eligible transition pair in a visible inactive voice", () => {
  const inactive = marked();
  Object.assign(inactive.bar, {
    voices: [
      { ...inactive.secondary, voice: 1 },
      { voice: 2, cells: [inactive.cell, inactive.destination] },
    ],
  });
  const firstStop = inactive.result.page.stops[0];
  if (!firstStop) throw new Error("Missing first caret stop.");
  Object.assign(firstStop, { event: inactive.cell2.event });
  expect(checked(inactive.result)).not.toBeNull();
});

function crossBar() {
  const fixture = marked();
  const { result, bar, barHead, staff, cell, destination } = fixture;
  Object.assign(barHead, { actualLength: "3/2" });
  Object.assign(cell, { onset: "1/2" });
  Object.assign(destination, { onset: "0" });
  const nextHead = { measure: "s1m2", number: 2, meter: { beats: 3, unit: 4 } };
  const nextBar = { ...bar, measure: nextHead.measure, voices: [{ voice: 1, cells: [destination] }] };
  Object.assign(bar, { voices: [{ voice: 1, cells: [cell] }] });
  Object.assign(staff, { bars: [bar, nextBar] });
  Object.assign(result.page.score, { measures: [barHead, nextHead], measureCount: 2 });
  Object.assign(result.page.stops[0] ?? {}, { onset: cell.onset });
  return { ...fixture, nextHead, nextBar };
}

function clippedOutgoing() {
  const fixture = crossBar();
  const { bar, barHead, staff, note, target, result } = fixture;
  Object.assign(staff, { bars: [bar] });
  Object.assign(result.page.score, { measures: [barHead] });
  Object.assign(note, {
    transitionTo: { note: target.note, kind: "hammerOn", ascending: true },
    transitionCandidate: { note: target.note, ascending: true, clipped: true },
  });
  return fixture;
}

function clippedIncoming() {
  const fixture = crossBar();
  const { result, staff, note, target, nextHead, nextBar, destination } = fixture;
  Object.assign(staff, { bars: [nextBar] });
  Object.assign(result.page.score, { measures: [nextHead] });
  Object.assign(result.page.stops[0] ?? {}, {
    measure: nextHead.measure,
    number: nextHead.number,
    onset: "0",
    event: destination.event,
  });
  Object.assign(target, { transitionFrom: { note: note.note, kind: "hammerOn", ascending: true } });
  return fixture;
}

it("restores a pickup into a different meter and clipped links only at an actual window edge", () => {
  for (const fixture of [crossBar(), clippedOutgoing(), clippedIncoming()])
    expect(checked(fixture.result)).toBe(fixture.result);
  const { result, target, note } = clippedIncoming();
  Object.assign(target, { transitionFrom: { note: note.note, kind: "hammerOn", ascending: false } });
  expect(checked(result)).toBeNull();
});

it.each([
  [clippedOutgoing, true, true],
  [clippedOutgoing, true, false],
  [clippedIncoming, false, true],
  [clippedIncoming, false, false],
] as const)(
  "requires playable room for a clipped direction (outgoing %s, ascending %s)",
  (projection, outgoing, ascending) => {
    const { part, result, note, target, pitch } = projection();
    Object.assign(part, {
      instrument: { kind: "fretted", strings: [{ string: 1, open: pitch, midi: 64 }], capo: 2, highestFret: 4 },
    });
    const visible = outgoing ? note : target;
    const hidden = outgoing ? target.note : note.note;
    const higher = outgoing === ascending;
    const near = (fret: 0 | 2) =>
      Object.assign(visible, {
        stop: { string: 1, fret },
        midi: 66 + fret,
        sounding: { step: fret === 0 ? "F" : "G", alteration: 1, octave: 4 },
      });
    Object.assign(visible, {
      [outgoing ? "transitionTo" : "transitionFrom"]: { note: hidden, kind: "shiftSlide", ascending },
    });
    if (outgoing) Object.assign(visible, { transitionCandidate: { note: hidden, ascending, clipped: true } });
    near(higher ? 0 : 2);
    expect(checked(result)).toBe(result);
    near(higher ? 2 : 0);
    expect(checked(result)).toBeNull();
    if (outgoing) {
      Reflect.deleteProperty(visible, "transitionTo");
      expect(checked(result)).toBeNull();
      near(higher ? 0 : 2);
      expect(checked(result)).toBe(result);
    }
  },
);

it("rejects transition projections that advertise a nonlinear score", () => {
  for (const { result } of [crossBar(), clippedOutgoing(), clippedIncoming()]) {
    Object.assign(result.page.score, { tieEditingUnavailable: true });
    expect(checked(result)).toBeNull();
  }
});

it("rejects malformed length, gaps, unplayable stops, visible clipping and reused hidden names in Restore", () => {
  const invalidPairs: Array<(fixture: ReturnType<typeof crossBar>) => unknown> = [
    ({ barHead }) => Reflect.deleteProperty(barHead, "actualLength"),
    ({ barHead }) => Object.assign(barHead, { actualLength: "6/4" }),
    ({ barHead }) => Object.assign(barHead, { actualLength: "0" }),
    ({ nextHead }) => Object.assign(nextHead, { number: 3 }),
    ({ destination }) => Object.assign(destination, { onset: "1/2" }),
    ({ note, target }) =>
      Object.assign(note, { transitionTo: { note: target.note, kind: "hammerOn", ascending: true } }),
    ({ note, target }) =>
      Object.assign(note, { transitionCandidate: { note: target.note, ascending: true, clipped: true } }),
    ({ target }) => Object.assign(target, { stop: { string: 1, fret: 4 } }),
  ];
  for (const change of invalidPairs) {
    const fixture = crossBar();
    change(fixture);
    expect(checked(fixture.result)).toBeNull();
  }
  const invalidClips: Array<(fixture: ReturnType<typeof clippedOutgoing>) => unknown> = [
    ({ result }) => Object.assign(result.page.score, { measureCount: 1 }),
    ({ result, staff, bar, nextHead }) => {
      Object.assign(result.page.score, { measureCount: 3, measures: [result.page.score.measures[0], nextHead] });
      const empty = { kind: "space", onset: "0", value: { ...step, base: "half", dots: 1 } };
      Object.assign(staff, {
        bars: [bar, { ...bar, measure: nextHead.measure, voices: [{ voice: 1, cells: [empty] }] }],
      });
    },
    ({ note, target }) =>
      Object.assign(note, { transitionCandidate: { note: target.note, ascending: true, clipped: false } }),
    ({ note, target }) =>
      Object.assign(note, { transitionCandidate: { note: target.note, ascending: false, clipped: true } }),
    ({ note, target }) => Object.assign(note, { transitionTo: { note: target.note, kind: "hammerOn" } }),
    ({ part, bar, cell, note, pitch, target }) => {
      const b = { ...pitch, step: "B", octave: 3 };
      Object.assign(part, {
        instrument: {
          kind: "fretted",
          strings: [
            { string: 1, open: pitch, midi: 64 },
            { string: 2, open: b, midi: 59 },
          ],
          capo: 0,
          highestFret: 24,
        },
      });
      const another = {
        ...note,
        note: "s1n3",
        written: b,
        sounding: b,
        midi: 59,
        stop: { string: 2, fret: 0 },
        transitionTo: { note: target.note, kind: "hammerOn", ascending: true },
      };
      Object.assign(bar, { voices: [{ voice: 1, cells: [{ ...cell, notes: [note, another] }] }] });
    },
  ];
  for (const change of invalidClips) {
    const fixture = clippedOutgoing();
    change(fixture);
    expect(checked(fixture.result)).toBeNull();
  }
});

it.each([
  ["pitched", visibleProjection],
  ["fretted", frettedProjection],
] as const)("keeps a true hidden tie endpoint on a %s tone", (_instrument, projection) => {
  const { result, note } = projection();
  Object.assign(result.page.score, { tieEditingUnavailable: true });
  Object.assign(note, { tieEndpoint: true });
  expect(checked(result)).toBe(result);
});

it.each([false, null, "true", 1, { hidden: true }])("rejects malformed hidden tie membership (%s)", (tieEndpoint) => {
  const { result, note } = frettedProjection();
  Object.assign(note, { tieEndpoint });
  expect(checked(result)).toBeNull();
});

it.each([{ vibrato: "wide" }, { tieFrom: "s1n2" }, { tieTo: "s1n2" }, { tieCandidate: "s1n2" }])(
  "rejects hidden tie membership combined with an explicit tone field (%o)",
  (fields) => {
    const { result, note } = frettedProjection();
    Object.assign(note, fields);
    expect(checked(result)).toBe(result);
    Object.assign(note, { tieEndpoint: true });
    expect(checked(result)).toBeNull();
  },
);

it.each([
  [undefined, true],
  ["slight", true],
  ["wide", true],
  ["off", false],
  ["Wide", false],
  [null, false],
  [1, false],
  [{ strength: "slight" }, false],
] as const)("validates the vibrato field of a returned tone (%s)", (vibrato, accepted) => {
  const { result, note } = frettedProjection();
  if (vibrato !== undefined) Object.assign(note, { vibrato });
  expect(checked(result) !== null).toBe(accepted);
});

it.each([
  ["pitched owner", ({ part }: Projection) => Object.assign(part, { instrument: { kind: "pitched" } })],
  ["no stop", ({ note }: Projection) => Object.assign(note, { stop: null })],
  ["missing string", ({ note }: Projection) => Object.assign(note, { stop: { string: 2, fret: 0 } })],
  ["drum sound", ({ note }: Projection) => Object.assign(note, { percussion: "Snare" })],
  ["existing tie", ({ note }: Projection) => Object.assign(note, { tieTo: "s1n2" })],
  ["conflicting mark", ({ note }: Projection) => Object.assign(note, { palmMute: true })],
] as const)("rejects returned vibrato on an unsupported tone (%s)", (_description, change) => {
  const fixture = frettedProjection();
  change(fixture);
  expect(checked(fixture.result)).not.toBeNull();
  Object.assign(fixture.note, { vibrato: "wide" });
  expect(checked(fixture.result)).toBeNull();
});

it("preserves restored vibrato on an existing stop beyond the playable fretboard", () => {
  const { result, note } = frettedProjection();
  Object.assign(note, {
    stop: { string: 1, fret: 25 },
    vibrato: "wide",
    diagnostics: ["This fret lies past the end of the neck."],
  });
  expect(checked(result)).toBe(result);
});

it.each(["slight", "wide"])("accepts %s tremolo-bar vibrato alongside a tone mark and diagnostics", (width) => {
  const { result, part, pitch, cell, note } = frettedProjection();
  Object.assign(part.instrument, {
    strings: [
      { string: 1, open: pitch, midi: 64 },
      { string: 2, open: pitch, midi: 64 },
    ],
  });
  Object.assign(note, {
    stop: { string: 1, fret: 25 },
    vibrato: "wide",
    diagnostics: ["This fret lies past the end of the neck."],
  });
  const sibling = { ...note, note: "s1n2", stop: { string: 2, fret: 0 }, vibrato: undefined, articulation: "dead" };
  Object.assign(cell, { tremoloBarVibrato: width, notes: [note, sibling] });
  expect(checked(result)).toBe(result);
  for (const membership of [{ tieEndpoint: true }, { tieFrom: "s1n3" }, { tieTo: "s1n3" }]) {
    Object.assign(cell, { notes: [note, { ...sibling, ...membership }] });
    expect(checked(result)).toBeNull();
  }
});

it.each([null, "off", "Wide", false, 1])("rejects malformed restored attack strength (%s)", (width) => {
  const { result, cell } = frettedProjection();
  Object.assign(cell, { tremoloBarVibrato: width });
  expect(checked(result)).toBeNull();
});

it("rejects marked rests, spaces, non-guitar attacks, missing stops and wholly Dead attacks", () => {
  const pitched = visibleProjection();
  Object.assign(pitched.cell, { tremoloBarVibrato: "slight" });
  expect(checked(pitched.result)).toBeNull();

  const { result, cell, cell2, note } = frettedProjection();
  Object.assign(cell2, { tremoloBarVibrato: "wide" });
  expect(checked(result)).toBeNull();
  Object.assign(cell2, { kind: "space" });
  expect(checked(result)).toBeNull();
  Reflect.deleteProperty(cell2, "tremoloBarVibrato");
  Object.assign(cell, { tremoloBarVibrato: "wide" });
  Object.assign(note, { stop: null });
  expect(checked(result)).toBeNull();
  Object.assign(note, { stop: { string: 1, fret: 0 }, articulation: "dead" });
  expect(checked(result)).toBeNull();
});

afterEach(() => {
  vi.useRealTimers();
});

describe("restore version receipt", () => {
  it("freezes the exact addressed write, including the bounded page and nested request", () => {
    const caret = { measure: "s1m1", onset: "0" };
    const tuplet = { actual: 3, normal: 2 };
    const page = { ...pageRequest, count: 24, caret, step: { ...step, tuplet } };
    const sent = restoreVersionCall(selection, "1", restore, page);
    caret.onset = "1";
    tuplet.actual = 5;
    expect(sent).toEqual({
      action: "restoreVersion",
      session: "s1",
      id: "1",
      revision: "7",
      operation: restore,
      source: "6a56941a9e0452809cb213467db3c7f50000000000000002",
      head: "6a56941a9e0452809cb213467db3c7f50000000000000004",
      page: {
        first: 1,
        count: 16,
        staff: "s1f2",
        voice: 2,
        caret: { measure: "s1m1", onset: "0" },
        step: { base: "quarter", dots: 0, tuplet: { actual: 3, normal: 2 } },
      },
    });
    for (const frozen of [sent, sent.page, sent.page.step, sent.page.step.tuplet, sent.page.caret]) {
      expect(Object.isFrozen(frozen)).toBe(true);
    }
  });

  it("accepts a repaired active lane when an unrelated staff remains empty after Undo", () => {
    const part = restoredPage.score.parts[0];
    if (!part) throw new Error("Missing test part.");
    const newer: RestoreVersionResult = {
      ...edited,
      page: {
        ...restoredPage,
        score: {
          ...restoredPage.score,
          revision: "9",
          parts: [{ ...part, staves: [...part.staves, { staff: "s1f2", bars: [{ ...activeBar, voices: [] }] }] }],
        },
        project: { id, dirty: false },
        canRedo: true,
        lastOperation: undo,
      },
    };
    expect(checked(edited)).toBe(edited);
    expect(checked(newer)).toBe(newer);
    expect(newer.reply).toEqual(edited.reply);
    expect(checked({ ...newer, page: { ...newer.page, staff: "s1f2" } })).toBeNull();
    expect(checked({ ...newer, page: { ...newer.page, voice: 2 } })).toBeNull();
  });

  it("requires a usable active lane and valid sibling structures on an Undo replay", () => {
    const replay = replayWithEmptyPart();
    const [active, sibling] = replay.page.score.parts;
    const bar = active?.staves[0]?.bars[0];
    if (!active || !sibling || !bar) throw new Error("Missing replay test structures.");
    for (const [object, change] of [
      [replay.page, { staff: "missing" }],
      [active, { staves: [] }],
      [sibling, { staves: null }],
      [sibling, { instrument: null }],
      [bar, { voices: [] }],
      [replay.page.score, { revision: "7" }],
    ] as const) {
      const previous = { ...object };
      Object.assign(object, change);
      expect(checked(replay)).toBeNull();
      Object.assign(object, previous);
    }
  });

  it("requires the addressed operation, exact receipt and a current managed page", () => {
    const page = restoredPage;
    const reply = edited.reply;
    for (const invalid of [
      null,
      { ...edited, kind: "saved" },
      { ...edited, session: "s2" },
      { ...edited, id: "2" },
      { ...edited, source: head },
      { ...edited, head: source },
      { ...edited, reply: { result: "stale", current: "8" } },
      { ...edited, reply: { ...reply, operation: undo } },
      { ...edited, reply: { ...reply, revision: "08" } },
      { ...edited, reply: { ...reply, revision: "9" } },
      { ...edited, reply: { ...reply, change: { ...reply.change, transaction: "s2t8" } } },
      { ...edited, reply: { ...reply, change: { ...reply.change, notes: ["s1n1"] } } },
      { ...edited, reply: { ...reply, change: { ...reply.change, events: false } } },
      { ...edited, page: { ...page, tabbed: undefined } },
      { ...edited, page: { ...page, project: { id, dirty: null } } },
      { ...edited, page: { ...page, lastOperation: undo } },
      { ...edited, page: { ...page, score: { ...page.score, session: "s2" } } },
      { ...edited, page: { ...page, score: { ...page.score, revision: "7" } } },
      { ...edited, page: { ...page, score: { ...page.score, revision: "18446744073709551616" } } },
      { ...edited, page: { ...page, stops: [{ ...page.stops[0], cell: 1 }] } },
      { ...edited, page: { ...page, stops: [{ ...page.stops[0], event: "s1e1" }] } },
    ]) {
      expect(checked(invalid)).toBeNull();
    }
  });

  it.each(malformedProjection)(
    "keeps the write unknown for a malformed %s and accepts one exact check",
    async (_name, corrupt) => {
      const broken = visibleProjection();
      corrupt(broken);
      expect(validDocumentPage(broken.result.page)).toBe(true);
      expect(checked(broken.result)).toBeNull();

      const { pending, attempts, send, sent, updates } = controlledRestore();
      const first = pending.send(send);
      attempts[0]?.resolve(broken.result);
      await first;
      expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
      const check = pending.send(send);
      const good = visibleProjection().result;
      attempts[1]?.resolve(good);
      await check;
      await pending.send(send);
      expect(sent).toHaveLength(2);
      expect(sent[1]).toBe(sent[0]);
      expect(pending.state()).toEqual({ kind: "accepted", result: good });
      expect(updates.mock.calls.filter(([state]) => state.kind === "accepted")).toHaveLength(1);
    },
  );

  it("accepts a pitched note, written rest, valid meter, ladder and staff dynamics", () => {
    const { result } = visibleProjection();
    expect(checked(result)).toBe(result);
  });

  it("accepts percussion with nullable pitches and a bar without a meter", () => {
    const { result, note, part, barHead } = visibleProjection();
    Object.assign(part, { instrument: { kind: "percussion" } });
    Object.assign(note, { written: null, sounding: null, midi: null, percussion: "Snare" });
    Object.assign(barHead, { meter: null });
    expect(checked(result)).toBe(result);
  });

  it("accepts a four-string fretted instrument independently of guitar setup eligibility", () => {
    const { result, part, note, pitch } = visibleProjection();
    Object.assign(part, {
      instrument: {
        kind: "fretted",
        highestFret: 24,
        capo: 0,
        strings: [
          { string: 1, open: pitch, midi: 64 },
          { string: 2, open: { step: "B", octave: 3, alteration: 0 }, midi: 59 },
          { string: 3, open: { step: "G", octave: 3, alteration: 0 }, midi: 55 },
          { string: 4, open: { step: "D", octave: 3, alteration: 0 }, midi: 50 },
        ],
      },
    });
    Object.assign(note, { stop: { string: 1, fret: 0 } });
    expect(checked(result)).toBe(result);
  });

  it("requires an explicit Unchanged receipt and keeps the previous last operation", () => {
    const unchanged = {
      ...edited,
      reply: { ...edited.reply, revision: "7", change: { kind: "unchanged" } },
      page: { ...restoredPage, score: { ...restoredPage.score, revision: "7" }, lastOperation: prior, canRedo: true },
    } satisfies RestoreVersionResult;
    expect(checked(unchanged)).toBe(unchanged);
    expect(checked({ ...unchanged, page: { ...unchanged.page, lastOperation: restore } })).toBeNull();
    expect(
      checked({ ...unchanged, reply: { ...unchanged.reply, change: { kind: "unchanged", transaction: "s1t8" } } }),
    ).toBeNull();
    expect(checked({ ...unchanged, reply: { ...unchanged.reply, revision: "8" } })).toBeNull();
  });
});

function controlledRestore() {
  vi.useFakeTimers();
  const updates = vi.fn();
  const pending = new PendingRestore(request, opening, validDocumentPage, updates);
  const attempts = [deferred<ProjectResult>(), deferred<ProjectResult>(), deferred<ProjectResult>()];
  const sent: RestoreVersionCall[] = [];
  const send = (call: RestoreVersionCall) => {
    const attempt = attempts[sent.length];
    if (!attempt) throw new Error("Unexpected Restore attempt.");
    sent.push(call);
    return attempt.promise;
  };
  return { pending, attempts, send, sent, updates };
}

const refused = () => new CallError("recoveryPending", "Finish the open recovery decision.");

describe("pending restore", () => {
  it("accepts one exact replay with a newer Undo page and a secondary part without staves", async () => {
    const replay = replayWithEmptyPart();
    const { pending, attempts, send, sent } = controlledRestore();
    const check = pending.send(send);
    attempts[0]?.resolve(replay);
    await check;
    expect(pending.state()).toEqual({ kind: "accepted", result: replay });
    const settled = pending.state();
    if (settled.kind !== "accepted") throw new Error("Missing replay acceptance.");
    expect(settled.result.reply).toBe(edited.reply);
    expect(settled.result.page).toBe(replay.page);
    expect(settled.result.page).toMatchObject({ score: { revision: "9" }, canRedo: true });
    await pending.send(send);
    expect(sent).toEqual([request]);
  });

  it.each(["recoveryPending", "projectStorageFailed"])(
    "retains the original late receipt when a resend refuses with %s",
    async (reason) => {
      const { pending, attempts, send, sent } = controlledRestore();
      const first = pending.send(send);
      await pending.send(send);
      expect(sent).toEqual([request]);
      await vi.advanceTimersByTimeAsync(5000);
      await first;
      expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
      const check = pending.send(send);
      attempts[1]?.reject(new CallError(reason, "The request was refused before writing."));
      await check;
      expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
      expect(sent[1]).toBe(sent[0]);
      attempts[0]?.resolve(edited);
      await Promise.resolve();
      expect(pending.state()).toEqual({ kind: "accepted", result: edited });
      await pending.send(send);
      expect(sent).toHaveLength(2);
    },
  );

  it("releases a first authoritative storage refusal without a resend", async () => {
    const { pending, attempts, send, sent } = controlledRestore();
    const first = pending.send(send);
    const error = new CallError("projectStorageFailed", "The project could not be stored.");
    attempts[0]?.reject(error);
    await first;
    expect(pending.state()).toEqual({ kind: "refused", error });
    await pending.send(send);
    expect(sent).toEqual([request]);
  });

  it.each([new Error("The connection was lost."), new CallError("unknownFutureFailure", "Unrecognized.")])(
    "keeps ambiguity from %s through a storage refusal until an exact acceptance",
    async (failure) => {
      const { pending, attempts, send, sent } = controlledRestore();
      const first = pending.send(send);
      attempts[0]?.reject(failure);
      await first;
      expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
      const check = pending.send(send);
      attempts[1]?.reject(new CallError("projectStorageFailed", "The project could not be stored."));
      await check;
      expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
      const last = pending.send(send);
      attempts[2]?.resolve(edited);
      await last;
      expect(pending.state()).toEqual({ kind: "accepted", result: edited });
      expect(sent.every((sent) => sent === request)).toBe(true);
    },
  );

  it("caps outstanding attempts and settles a transient refusal after both transports drain", async () => {
    const { pending, attempts, send, sent } = controlledRestore();
    const first = pending.send(send);
    await vi.advanceTimersByTimeAsync(5000);
    await first;
    const check = pending.send(send);
    await vi.advanceTimersByTimeAsync(5000);
    await check;
    expect(pending.state()).toEqual({ kind: "unknown", canCheck: false });
    await pending.send(send);
    expect(sent).toHaveLength(2);
    attempts[1]?.reject(refused());
    await Promise.resolve();
    expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
    const last = refused();
    attempts[0]?.reject(last);
    await Promise.resolve();
    expect(pending.state()).toEqual({ kind: "refused", error: last });
  });

  it("retains ambiguity from a malformed success through a later transient refusal", async () => {
    const { pending, attempts, send, sent } = controlledRestore();
    const first = pending.send(send);
    attempts[0]?.resolve({ kind: "cancelled" });
    await first;
    expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
    const check = pending.send(send);
    attempts[1]?.reject(refused());
    await check;
    expect(pending.state()).toEqual({ kind: "unknown", canCheck: true });
    const final = pending.send(send);
    attempts[2]?.resolve(edited);
    await final;
    expect(sent.every((sent) => sent === request)).toBe(true);
    expect(pending.state()).toEqual({ kind: "accepted", result: edited });
  });

  it.each([
    ["staleSavedHead", "refused"],
    ["closedSession", "unavailable"],
    ["projectUncertain", "unavailable"],
  ] as const)("settles %s while an older reply is pending", async (reason, kind) => {
    const { pending, attempts, send } = controlledRestore();
    const first = pending.send(send);
    await vi.advanceTimersByTimeAsync(5000);
    await first;
    const check = pending.send(send);
    const error = new CallError(reason, "Confirm authority from the project.");
    attempts[1]?.reject(error);
    await check;
    attempts[0]?.resolve(edited);
    await Promise.resolve();
    expect(pending.state()).toEqual({ kind, error });
  });

  it("drops the result of a retired intent and frees its local wait", async () => {
    const { pending, attempts, send, updates } = controlledRestore();
    const first = pending.send(send);
    pending.retire();
    await first;
    attempts[0]?.resolve(edited);
    await Promise.resolve();
    expect(updates.mock.calls.map(([state]) => state.kind)).toEqual(["checking", "retired"]);
  });
});

it("validates the real writer receipt and replay alongside the current Undo page", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-check-"));
  const port = startManagedRust(library);
  try {
    let current = await port.open("guitar", openingPage(), operation());
    const apply = async (action: Action) => {
      const result = await port.submit(
        { session: current.score.session, expected: current.score.revision, operation: operation(), action },
        requestFor(current),
      );
      expect(result.reply.result).toBe("done");
      current = result.page;
      return result;
    };
    const insert = await apply({
      do: "edit",
      edits: [
        {
          do: "insertFret",
          at: { staff: current.staff, voice: 1, measure: current.score.measures[0]?.measure ?? "", onset: "0" },
          value: step,
          stop: { string: 1, fret: 0 },
        },
      ],
    });
    if (insert.reply.result !== "done" || insert.reply.change.kind !== "edited") throw new Error("Missing insertion.");
    const note = insert.reply.change.notes[0];
    if (!note) throw new Error("Missing note.");
    const target = () => ({ session: current.score.session, revision: current.score.revision });
    const save = () => port.project({ ...target(), action: "save", operation: operation() });
    const first = await save();
    if (first.kind !== "saved") throw new Error("Missing first Save.");
    await apply({ do: "edit", edits: [{ do: "changeFret", note, stop: { string: 1, fret: 2 } }] });
    const second = await save();
    if (second.kind !== "saved") throw new Error("Missing second Save.");
    await apply({ do: "edit", edits: [{ do: "changeFret", note, stop: { string: 1, fret: 5 } }] });

    const history = new SavedVersions(savedVersionReads(port), target(), () => true);
    await history.refresh();
    history.select("before", first.version);
    const chosen = history.restoreSelection();
    const confirmation = chosen && history.prepareRestore(chosen);
    if (!confirmation) throw new Error("Missing Restore confirmation.");
    let confirmed: RestoreVersionCall | undefined;
    confirmation.confirm((chosen) => {
      confirmed = restoreVersionCall(chosen, first.project.id, operation(), requestFor(current));
    });
    if (!confirmed) throw new Error("No confirmed Restore.");
    expect(confirmed).toMatchObject({ source: first.version, head: second.version });
    const basis = current;
    const result = checkedRestoreReply(confirmed, basis, await port.project(confirmed), validDocumentPage);
    if (!result) throw new Error("The actual host receipt was rejected.");
    expect(result).toMatchObject({
      kind: "restored",
      reply: { revision: "4", change: { kind: "edited", notes: [], events: [] } },
      page: { score: { revision: "4" }, project: { id: first.project.id, dirty: true } },
    });
    const firstNote = (page: Page) => page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
    expect(firstNote(result.page)).toMatchObject({ notes: [{ note, stop: { string: 1, fret: 0 }, midi: 64 }] });

    current = result.page;
    await apply({ do: "undo" });
    expect(firstNote(current)).toMatchObject({ notes: [{ note, stop: { string: 1, fret: 5 }, midi: 69 }] });
    const replay = checkedRestoreReply(confirmed, basis, await port.project(confirmed), validDocumentPage);
    expect(replay?.reply).toEqual(result.reply);
    expect(replay?.page).toMatchObject({ score: { revision: "5" }, canUndo: true, canRedo: true });
    expect(firstNote(replay?.page ?? result.page)).toMatchObject({ notes: [{ note, stop: { string: 1, fret: 5 } }] });
    expect(await port.project({ ...target(), action: "listVersions" })).toMatchObject({
      versions: [first.version, second.version],
      head: second.version,
    });
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

it("waits for another tab's unsettled Copy and keeps its acknowledged clipboard after Restore", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-copy-"));
  const port = startManagedRust(library);
  const copied = deferred<Submitted>();
  const release = deferred<void>();
  let copying: Promise<void> | undefined;
  try {
    const project = vi.fn(port.project);
    const desk = new DocumentDesk({
      ...port,
      project,
      submit: async (intent, request) => {
        const answer = await port.submit(intent, request);
        if (intent.action.do === "beats" && intent.action.passage.command === "copy") {
          copied.resolve(answer);
          await release.promise;
        }
        return answer;
      },
    });
    await desk.start();
    const destination = desk.state().active;
    if (!destination) throw new Error("Missing Restore destination.");
    await enterFret(destination.editor, 0);
    expect(await destination.editor.saveDocument()).toBe(true);
    await destination.editor.perform({ do: "undo" });
    const working = state(destination.editor).page;
    expect(working.project?.dirty).toBe(true);
    await desk.open("guitarDuo");
    const source = desk.state().active;
    if (!source || source === destination) throw new Error("Missing Copy source.");
    copying = source.editor.passage("copy");
    expect((await copied.promise).beatClipboard).toMatchObject({ count: 1 });
    expect(desk.select(destination.id)).toBe(true);
    const { editor } = destination;
    const scope = editor.savedVersionScope();
    const owns = () => desk.state().active === destination;
    if (!scope) throw new Error("Missing saved-version scope.");
    const history = editor.savedVersions(scope, owns);
    await history?.refresh();
    const head = history?.state().page?.head;
    if (!head) throw new Error("Missing saved head.");
    history.select("before", head);
    const selection = history.restoreSelection();
    if (!selection) throw new Error("Missing Restore selection.");

    expect(editor.restoreAvailable()).toBe(false);
    expect(await editor.restoreSavedVersion(scope, selection, owns)).toBe(false);
    expect(project.mock.calls.every(([call]) => call.action !== "restoreVersion")).toBe(true);
    release.resolve();
    await copying;
    expect(editor.hasPassageClipboard()).toBe(true);
    expect(editor.restoreAvailable()).toBe(true);
    expect(await editor.restoreSavedVersion(scope, selection, owns)).toBe(true);
    await editor.idle();
    expect(state(editor).page).toMatchObject({
      score: { revision: (BigInt(working.score.revision) + 1n).toString() },
      project: { dirty: false },
    });
    expect(editor.hasPassageClipboard()).toBe(true);
    expect(state(source.editor).page.score.session).toBe(source.id);
    expect(project.mock.calls.filter(([call]) => call.action === "restoreVersion")).toHaveLength(1);
  } finally {
    release.resolve();
    await copying;
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

it("a denied Play keeps an unrelated transport error during a checked no-op Restore", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-play-denial-"));
  const port = startManagedRust(library);
  const held = deferred<void>();
  const accepted = deferred<void>();
  let writing: Promise<boolean> | undefined;
  try {
    const noPreview = new Error("Unrelated generated preview failure.");
    const player = vi.fn(() => {
      throw noPreview;
    });
    const restoreCalls = vi.fn(port.project);
    const editor = new Editor(
      {
        ...port,
        project: async (call) => {
          const result = await restoreCalls(call);
          if (call.action === "restoreVersion") {
            accepted.resolve();
            await held.promise;
          }
          return result;
        },
        preview: async () => {
          throw new Error("A real player should never be prepared.");
        },
      },
      player,
    );
    await editor.open("guitar");
    await enterFret(editor, 0);
    expect(await editor.saveDocument()).toBe(true);
    await editor.play();
    const previousError = editor.playback();
    expect(previousError).toMatchObject({ phase: "error", message: noPreview.message });
    const scope = editor.savedVersionScope();
    if (!scope) throw new Error("Missing Restore scope.");
    const history = editor.savedVersions(scope, () => true);
    await history?.refresh();
    const head = history?.state().page?.head;
    if (!head) throw new Error("Missing saved head.");
    history.select("before", head);
    const source = history.restoreSelection();
    if (!source) throw new Error("Missing Restore selection.");

    writing = editor.restoreSavedVersion(scope, source, () => true);
    await accepted.promise;
    expect(editor.project().status).toBe("retryRestore");
    await editor.play();
    expect(player).toHaveBeenCalledTimes(1);
    expect(editor.playback()).toBe(previousError);
    held.resolve();
    await writing;
    await editor.idle();
    expect(editor.playback()).toBe(previousError);
    expect(editor.project()).toMatchObject({ status: "ready", restore: null, error: null });
    expect(restoreCalls.mock.calls.filter(([call]) => call.action === "restoreVersion")).toHaveLength(1);
  } finally {
    held.resolve();
    await writing;
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

it("retires a stale-head warning when the same editor opens a different session", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-owner-"));
  const port = startManagedRust(library);
  try {
    let race = true;
    const editor = new Editor({
      ...port,
      project: async (call) => {
        if (call.action === "restoreVersion" && race) {
          race = false;
          const saved = await port.project({
            action: "save",
            session: call.session,
            revision: call.revision,
            operation: operation(),
          });
          expect(saved.kind).toBe("saved");
        }
        return port.project(call);
      },
    });
    const before = async () => {
      const scope = editor.savedVersionScope();
      if (!scope) throw new Error("Missing Restore scope.");
      const history = editor.savedVersions(scope, () => true);
      await history?.refresh();
      const head = history?.state().page?.head;
      if (!head) throw new Error("Missing saved head.");
      history.select("before", head);
      const selection = history.restoreSelection();
      if (!selection) throw new Error("Missing Restore selection.");
      return { scope, selection };
    };
    await editor.open("guitar");
    await enterFret(editor, 0);
    expect(await editor.saveDocument()).toBe(true);
    const old = await before();
    expect(await editor.restoreSavedVersion(old.scope, old.selection, () => true)).toBe(true);
    await editor.idle();
    expect(editor.project().restoreHeadWarning).toMatchObject({
      session: old.selection.session,
      head: old.selection.head,
    });
    expect(editor.restoreAvailable()).toBe(false);

    await editor.closeProject();
    expect(state(editor).page.score.session).not.toBe(old.selection.session);
    expect(editor.project().restoreHeadWarning).toBeNull();
    expect(editor.project().restore).toBeNull();
    expect(await editor.saveDocument()).toBe(true);
    const fresh = await before();
    expect(editor.restoreAvailable()).toBe(true);
    expect(await editor.restoreSavedVersion(fresh.scope, fresh.selection, () => true)).toBe(true);
    await editor.idle();
    expect(editor.project().notice?.text).toBe("The working score already matched Save 1.");
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

it("keeps a playable TAB lane when a surviving restored note has no representable stop", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-unplaced-"));
  const port = startManagedRust(library);
  try {
    const editor = new Editor({
      ...port,
      project: async (call) => {
        const result = await port.project(call);
        if (result.kind === "restored") {
          const note = result.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
          if (note?.kind !== "notes" || !note.notes[0]) throw new Error("Missing Restore note.");
          Object.assign(note.notes[0], { stop: null });
        }
        return result;
      },
    });
    await editor.open("guitar");
    await enterFret(editor, 0);
    const note = state(editor).selected;
    expect(note).toBeTruthy();
    expect(await editor.saveDocument()).toBe(true);
    await editor.perform({ do: "string", by: 1 });
    expect(state(editor)).toMatchObject({ selected: note, string: 2 });

    const scope = editor.savedVersionScope();
    if (!scope) throw new Error("Missing Restore scope.");
    const history = editor.savedVersions(scope, () => true);
    await history?.refresh();
    const head = history?.state().page?.head;
    if (!head) throw new Error("Missing saved head.");
    history.select("before", head);
    const source = history.restoreSelection();
    if (!source) throw new Error("Missing Restore selection.");
    expect(await editor.restoreSavedVersion(scope, source, () => true)).toBe(true);
    await editor.idle();
    expect(state(editor)).toMatchObject({ selected: null, string: 2, view: "tab" });
    expect(state(editor).page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0]).toMatchObject({
      kind: "notes",
      notes: [{ note, stop: null }],
    });
  } finally {
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});

it("keeps the active score and Restore intent when a malformed bend precedes a late checked receipt", async () => {
  const library = await mkdtemp(join(tmpdir(), "too-loud-restore-bend-"));
  const port = startManagedRust(library);
  const receivedCheck = deferred<RestoreVersionResult>();
  const releaseCheck = deferred<void>();
  const sent: RestoreVersionCall[] = [];
  let malformed: Page | undefined;
  let checking: Promise<boolean> | undefined;
  const bend = [
    [0, 0],
    [65, 4],
    [100, 4],
  ] as const;
  try {
    const desk = new DocumentDesk({
      ...port,
      project: async (call) => {
        const result = await port.project(call);
        if (call.action !== "restoreVersion" || result.kind !== "restored") return result;
        sent.push(call);
        if (sent.length > 1) {
          receivedCheck.resolve(result);
          await releaseCheck.promise;
          return result;
        }
        const broken = structuredClone(result);
        const first = broken.page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
        if (first?.kind !== "notes" || !first.notes[0]) throw new Error("Missing Restore tone.");
        Object.assign(first.notes[0], {
          bend: [
            [0, 0],
            [65, 4],
            [64, 4],
            [100, 4],
          ],
        });
        malformed = broken.page;
        return broken;
      },
    });
    await desk.start();
    const document = desk.state().active;
    if (!document) throw new Error("Missing the active guitar.");
    const { editor } = document;
    const owns = () => desk.state().active === document;
    await enterFret(editor, 3);
    const written = selectedNote(state(editor));
    expect(written).toMatchObject({ stop: { string: 1, fret: 3 }, midi: 67 });
    for (const curve of [bend, "off"] as const) {
      const draft = editor.beginBend(state(editor), () => true);
      if (!draft) throw new Error("Missing Bend draft.");
      expect(await editor.applyBend(draft, curve, () => true)).toEqual({ kind: "applied" });
      expect(editor.finishBend(draft)).toBe(true);
      if (curve === bend) expect(await editor.saveDocument()).toBe(true);
    }

    const before = state(editor);
    expect(selectedNote(before)).toEqual(written);
    const scope = editor.savedVersionScope();
    if (!scope) throw new Error("Missing saved-version scope.");
    const versions = editor.savedVersions(scope, owns);
    await versions?.refresh();
    const head = versions?.state().page?.head;
    if (!head) throw new Error("Missing saved head.");
    versions.select("before", head);
    const selection = versions.restoreSelection();
    if (!selection) throw new Error("Missing Restore selection.");

    expect(await editor.restoreSavedVersion(scope, selection, owns)).toBe(true);
    await editor.idle();
    expect(validDocumentPage(malformed)).toBe(true);
    expect(state(editor).page).toBe(before.page);
    expect(state(editor).selected).toBe(before.selected);
    expect(owns()).toBe(true);
    expect(editor.project()).toMatchObject({ status: "retryRestore", restore: "retry", notice: null });
    expect(editor.documentBlock("switch")).toMatchObject({ kind: "restore" });
    expect(editor.documentBlock("close")).toMatchObject({ kind: "restore" });
    expect(sent).toHaveLength(1);

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    checking = editor.checkRestoreResult();
    const good = await receivedCheck.promise;
    expect(sent).toHaveLength(2);
    expect(sent[1]).toBe(sent[0]);
    await vi.advanceTimersByTimeAsync(PROJECT_REPLY_MS);
    await checking;
    expect(state(editor).page).toBe(before.page);
    expect(editor.project()).toMatchObject({ status: "retryRestore", restore: "retry" });

    releaseCheck.resolve();
    await vi.advanceTimersByTimeAsync(0);
    await editor.idle();
    expect(owns()).toBe(true);
    expect(state(editor).page.score).toEqual(good.page.score);
    expect(state(editor).page.score.revision).toBe(String(BigInt(before.page.score.revision) + 1n));
    expect(state(editor).page.lastOperation).toBe(sent[0]?.operation);
    expect(state(editor).selected).toBe(before.selected);
    expect(selectedNote(state(editor))).toEqual({ ...written, bend });
    expect(editor.project()).toMatchObject({ status: "ready", restore: null, notice: { text: "Save 1 restored." } });
    vi.useRealTimers();

    await editor.perform({ do: "undo" });
    expect(selectedNote(state(editor))).toEqual(written);
  } finally {
    releaseCheck.resolve();
    await checking;
    vi.useRealTimers();
    port.end();
    await port.exited;
    await rm(library, { recursive: true, force: true });
  }
});
