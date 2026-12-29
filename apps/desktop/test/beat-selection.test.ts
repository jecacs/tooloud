import { expect, test, vi } from "vitest";
import { selectedBeats } from "../src/editor/beat-selection.ts";
import {
  currentCell,
  currentStop,
  Editor,
  type Gesture,
  selectedNote,
  transitionGesture,
} from "../src/editor/editor.ts";
import { gestureFor } from "../src/editor/keys.ts";
import type { BarCommand, Page } from "../src/session/protocol.ts";
import { startRust } from "./rust.ts";

function now(editor: Editor) {
  const state = editor.state();
  if (!state) throw new Error("Missing open score.");
  return state;
}

const shiftRight = {
  key: "ArrowRight",
  code: "ArrowRight",
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: true,
};

test("Shift+Right protects a written Guitar 2 passage and leaves the chosen chord tone active", async () => {
  const rust = startRust();
  try {
    const submit = vi.fn(rust.submit);
    const preview = vi.fn(async () => {
      throw new Error("Beat selection must block a preview request.");
    });
    const makePlayer = vi.fn(() => {
      throw new Error("Beat selection must block player creation.");
    });
    const editor = new Editor({ ...rust, submit, preview }, makePlayer);
    editor.toggleLoop();
    await editor.open("guitarDuo");
    const { score } = now(editor).page;
    const second = score.parts[1]?.staves[0]?.staff;
    if (!second) throw new Error("Missing second guitar.");
    expect(await editor.selectTrack(second, score)).toBe(true);
    await editor.bars("copy");
    await editor.perform({ do: "time", by: 1 });
    await editor.perform({ do: "line", by: -1 });
    await editor.perform({ do: "digit", digit: 3 });
    await editor.perform({ do: "confirm" });
    for (const digit of [4, 5, 6]) {
      await editor.perform({ do: "time", by: 1 });
      await editor.perform({ do: "digit", digit });
      await editor.perform({ do: "confirm" });
    }
    for (let i = 0; i < 3; i++) await editor.perform({ do: "time", by: -1 });
    const before = now(editor);
    const chord = currentCell(before);
    expect(chord.kind === "notes" && chord.notes.length).toBe(2);
    expect(selectedNote(before)?.stop).toEqual({ string: 2, fret: 3 });
    expect(currentStop(before)).toMatchObject({ number: 1, onset: "1" });
    expect(before.page.clipboard?.token).toBeTruthy();
    submit.mockClear();

    const extension = gestureFor(shiftRight, false);
    if (!extension || extension.do === "toggleTie") throw new Error("Missing Shift+Right gesture.");
    await editor.perform(extension, before.page.score);
    await editor.perform(extension, before.page.score);
    const selected = now(editor);
    const edits: Gesture[] = [
      { do: "eraseDigit" },
      { do: "delete" },
      { do: "digit", digit: 1 },
      { do: "confirm" },
      { do: "addTone" },
      { do: "rest" },
      { do: "triplet" },
      { do: "setLetRing", note: before.selected ?? "", enabled: true },
      { do: "setArticulation", articulation: "dead", note: before.selected ?? "", enabled: true },
    ];
    for (const edit of edits) await editor.perform(edit, before.page.score, () => true);
    const commands: BarCommand[] = [
      "cut",
      "copy",
      "paste",
      "pasteInsert",
      "duplicate",
      "clear",
      "delete",
      "insertBefore",
    ];
    for (const command of commands) await editor.bars(command);
    editor.toggleLoop();
    await editor.play();
    expect(editor.playback().loop).toBe(true);
    expect(makePlayer).not.toHaveBeenCalled();
    expect(preview).not.toHaveBeenCalled();

    expect(selected.range).toMatchObject({
      kind: "beats",
      staff: second,
      voice: 1,
      anchor: { bar: { number: 1 }, onset: "1", event: currentStop(before).event },
      focus: { bar: { number: 1 }, onset: "3" },
    });
    expect(now(editor).range).toBe(selected.range);
    expect(selectedNote(now(editor))?.note).toBe(before.selected);
    expect(now(editor).page).toBe(before.page);
    expect(now(editor).barNotice).toMatch(/unavailable/i);
    expect(submit).not.toHaveBeenCalled();
    const range = selected.range;
    if (range?.kind !== "beats") throw new Error("Expected a beat selection.");
    const cells = selectedBeats(selected.page, range);
    expect(cells.map(({ stop }) => stop.onset)).toEqual(["1", "2", "3"]);
    expect(new Set(cells.map(({ cell }) => cell.event)).size).toBe(3);
    expect(cells.flatMap(({ cell }) => (cell.kind === "notes" ? cell.notes : []))).toHaveLength(4);

    await editor.perform({ do: "extendBeats", by: -1 });
    await editor.perform({ do: "extendBeats", by: -1 });
    expect(now(editor).range).toMatchObject({ kind: "beats", anchor: range.anchor, focus: range.anchor });
    await editor.perform({ do: "extendBeats", by: -1 });
    expect(now(editor).range).toMatchObject({ kind: "beats", anchor: range.anchor, focus: { onset: "0" } });
    await editor.perform({ do: "cancel" });
    expect(now(editor).range).toBeNull();
    expect(now(editor).selected).toBe(before.selected);
    expect(now(editor).page).toBe(before.page);
    await editor.perform({ do: "undo" });
    expect(submit.mock.calls.map(([intent]) => intent.action.do)).toEqual(["undo"]);
    const undone = now(editor).page;
    const first = undone.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
    const secondCells = undone.score.parts[1]?.staves[0]?.bars[0]?.voices[0]?.cells;
    expect(first).toMatchObject({ kind: "notes", notes: [{ midi: 64 }] });
    expect(secondCells?.map(({ kind }) => kind)).toEqual(["notes", "notes", "notes", "notes"]);
    expect(undone.score.parts[1]?.staves[0]?.bars[1]?.voices[0]?.cells[0]?.kind).toBe("space");
  } finally {
    rust.end();
  }
});

function pendingPage() {
  let resolve!: (page: Page) => void;
  const promise = new Promise<Page>((accept) => {
    resolve = accept;
  });
  return { promise, resolve };
}

const extend = (by: -1 | 1 = 1) => ({ do: "extendBeats", by }) as const;
const move = (by: -1 | 1 = 1) => ({ do: "time", by }) as const;

async function writeFret(editor: Editor, digit: number) {
  await editor.perform({ do: "digit", digit });
  await editor.perform({ do: "confirm" });
}

async function tripletAtEdge(editor: Editor, marked = false) {
  await editor.open("guitarDuo");
  await editor.perform({ do: "goto", bar: 16 });
  for (let i = 0; i < 3; i++) await editor.perform(move());
  await editor.perform({ do: "base", base: "eighth" });
  await editor.perform({ do: "triplet" });
  await writeFret(editor, 3);
  await editor.perform(move());
  await editor.perform({ do: "rest" });
  await editor.perform(move());
  await writeFret(editor, 5);
  await editor.perform(move());
  expect(currentStop(now(editor))).toMatchObject({ number: 17, onset: "0" });
  await writeFret(editor, 6);
  if (marked) {
    await editor.perform(move(-1));
    const gesture = transitionGesture(now(editor), "shiftSlide");
    if (!gesture) throw new Error("Missing the written triplet transition.");
    await editor.perform(gesture, gesture.basis.page.score, () => true);
    expect(selectedNote(now(editor))?.transitionTo?.kind).toBe("shiftSlide");
  }
  await editor.perform({ do: "goto", bar: 1 });
  await editor.perform({ do: "goto", bar: 16 });
  const start = now(editor).page.stops.find(({ number, onset }) => number === 16 && onset === "3");
  if (!start) throw new Error("Missing first written triplet.");
  const { page } = now(editor);
  await editor.perform({
    do: "click",
    click: {
      score: page.score,
      staff: page.staff,
      measure: start.measure,
      onset: start.onset,
      view: "tab",
      inside: null,
      place: null,
      string: 1,
      note: null,
    },
  });
  await editor.perform(extend());
  await editor.perform(extend());
  return now(editor);
}

test.each([false, true])(
  "requests one adjacent window with the exact triplet anchor and preserves the written rest (marked %s)",
  async (marked) => {
    const rust = startRust();
    try {
      const read = vi.fn(rust.read);
      const editor = new Editor({ ...rust, read });
      const before = await tripletAtEdge(editor, marked);
      read.mockClear();
      expect(before.page.score.measures.at(-1)?.number).toBe(16);
      await editor.perform(extend());
      expect(read).toHaveBeenCalledExactlyOnceWith(
        before.page.score.session,
        expect.objectContaining({ first: 2, count: 16, caret: { measure: currentStop(before).measure, onset: "3" } }),
      );
      const after = now(editor);
      const range = after.range;
      if (range?.kind !== "beats") throw new Error("Missing boundary selection.");
      expect(selectedBeats(after.page, range).map(({ stop, cell }) => [stop.number, stop.onset, cell.kind])).toEqual([
        [16, "3", "notes"],
        [16, "10/3", "rest"],
        [16, "11/3", "notes"],
        [17, "0", "notes"],
      ]);
      expect(after.selected).toBe(before.selected);
      expect(currentStop(after)).toEqual(currentStop(before));
      expect(after.page.canUndo).toEqual(before.page.canUndo);
      expect(after.page.clipboard).toEqual(before.page.clipboard);

      // In the next bar the selected triplet is followed by empty time.
      await editor.perform(extend());
      expect(now(editor).range).toBe(range);
      expect(now(editor).barNotice).toMatch(/unwritten time/);
      await editor.perform(extend(-1));
      expect(now(editor).range).toMatchObject({ kind: "beats", focus: { onset: "11/3" } });
    } finally {
      rust.end();
    }
  },
);

test.each(["cancel", "escape", "stale", "malformed", "forged clipping", "gap", "timeout", "valid"] as const)(
  "a %s boundary read never queues refused writes for later",
  async (mode) => {
    const rust = startRust();
    try {
      let hold = false;
      const received = pendingPage();
      const release = pendingPage();
      const submit = vi.fn(rust.submit);
      const editor = new Editor({
        ...rust,
        submit,
        read: async (session, request) => {
          const result = await rust.read(session, request);
          if (!hold) return result;
          received.resolve(result);
          return release.promise;
        },
      });
      const before = await tripletAtEdge(editor);
      submit.mockClear();
      hold = true;
      if (mode === "timeout") vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      const move = editor.perform(extend());
      const reply = await received.promise;
      await editor.perform({ do: "delete" });
      await editor.perform({ do: "digit", digit: 7 });
      await editor.perform({ do: "bars", command: "cut" });
      await editor.bars("copy");
      expect(editor.canPassage("copy")).toBe(false);
      await editor.passage("copy");
      await editor.passage("clear");
      if (mode === "cancel") editor.cancelBeatExtension();
      if (mode === "escape") await editor.perform({ do: "cancel" });
      if (mode === "timeout") {
        await vi.advanceTimersByTimeAsync(5001);
        await move;
      }
      if (mode === "forged clipping" || mode === "gap") {
        const byNumber = (number: number) => {
          const index = reply.score.measures.findIndex((head) => head.number === number);
          return reply.score.parts[0]?.staves[0]?.bars[index]?.voices[0]?.cells;
        };
        const attack = byNumber(16)?.at(-1);
        const source = attack?.kind === "notes" ? attack.notes[0] : undefined;
        if (!source?.transitionCandidate) throw new Error("Missing a now-visible transition candidate.");
        if (mode === "forged clipping") Object.assign(source.transitionCandidate, { clipped: true });
        else Object.assign(byNumber(17)?.[0] ?? {}, { onset: "1/3" });
      }
      release.resolve(
        mode === "stale"
          ? { ...reply, score: { ...reply.score, revision: "0" } }
          : mode === "malformed"
            ? { ...reply, stops: reply.stops.filter(({ onset, number }) => number !== 17 || onset !== "0") }
            : reply,
      );
      await move;
      await editor.idle();
      const after = now(editor);
      expect(after.selected).toBe(before.selected);
      if (mode === "valid") {
        expect(after.page.score.measures.at(-1)?.number).toBe(17);
        expect(after.range).toMatchObject({ kind: "beats", focus: { bar: { number: 17 }, onset: "0" } });
      } else {
        expect(after.page).toBe(before.page);
        expect(after.range).toBe(mode === "escape" ? null : before.range);
      }
      expect(now(editor).typed).toBe("");
      expect(submit).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
      rust.end();
    }
  },
);

test("Shift+Right refuses a buffered fret without entering it", async () => {
  const rust = startRust();
  try {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    await editor.perform({ do: "digit", digit: 1 });
    await editor.perform(extend());
    expect(now(editor).range ?? null).toBeNull();
    expect(now(editor).typed).toBe("1");
    expect(now(editor).barNotice).toMatch(/finish the fret/);
    expect(submit).not.toHaveBeenCalled();
  } finally {
    rust.end();
  }
});

test("across sixteen written bars the next extension leaves the entire selection intact", async () => {
  const rust = startRust();
  try {
    const read = vi.fn(rust.read);
    const editor = new Editor({ ...rust, read });
    await editor.open("guitarDuo");
    await editor.perform({ do: "goto", bar: 2 });
    await editor.perform({ do: "base", base: "whole" });
    for (let bar = 2; bar <= 18; bar++) {
      await editor.perform({ do: "rest" });
      if (bar < 18) await editor.perform({ do: "bar", by: 1 });
    }
    await editor.perform({ do: "goto", bar: 1 });
    await editor.perform({ do: "goto", bar: 2 });
    read.mockClear();
    for (let bar = 3; bar <= 17; bar++) await editor.perform(extend());
    const before = now(editor);
    const range = before.range;
    if (range?.kind !== "beats") throw new Error("Missing sixteen-bar selection.");
    expect(selectedBeats(before.page, range).map(({ stop }) => stop.number)).toEqual(
      Array.from({ length: 16 }, (_, index) => index + 2),
    );
    expect(selectedBeats({ ...before.page, voice: 2 }, range)).toEqual([]);
    await editor.perform(extend());
    expect(read).toHaveBeenCalledTimes(1);
    expect(now(editor).page).toBe(before.page);
    expect(now(editor).range).toBe(range);
    expect(now(editor).barNotice).toContain("up to 16 bars");
    const otherStaff = before.page.score.parts[1]?.staves[0]?.staff;
    if (!otherStaff) throw new Error("Missing other staff.");
    await editor.selectTrack(otherStaff, before.page.score);
    expect(now(editor).range).toBeNull();
    expect(now(editor).page.staff).toBe(otherStaff);
  } finally {
    rust.end();
  }
});

test("a drag between two different staves or different revisions cannot move the caret", async () => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    await editor.open("guitarDuo");
    const before = now(editor);
    const { score, staff } = before.page;
    const { measure, onset } = currentStop(before);
    const otherStaff = score.parts[1]?.staves[0]?.staff;
    if (!otherStaff || !before.selected) throw new Error("Missing written attacks.");
    const hit = {
      score,
      staff,
      measure,
      onset,
      note: before.selected,
      view: "tab",
      string: null,
      place: null,
      inside: null,
    } as const;
    editor.selectBeats(hit, { ...hit, staff: otherStaff });
    expect(now(editor).range ?? null).toBeNull();
    editor.selectBeats(hit, { ...hit, score: { ...score, revision: "99" } });
    expect(now(editor).range ?? null).toBeNull();
    expect(now(editor).caret).toBe(before.caret);
    expect(now(editor).selected).toBe(before.selected);
    expect(now(editor).page).toBe(before.page);
  } finally {
    rust.end();
  }
});

test.each(["missing tone", "wrong voice", "valid"] as const)(
  "a cross-staff click checks its %s projection before publishing it",
  async (mode) => {
    const rust = startRust();
    try {
      const read = vi.fn(async (...args: Parameters<typeof rust.read>) => {
        const page = await rust.read(...args);
        return mode === "wrong voice" ? { ...page, voice: 2 } : page;
      });
      const editor = new Editor({ ...rust, read });
      await editor.open("piano");
      await editor.perform(extend());
      const before = now(editor);
      expect(before.range?.kind).toBe("beats");
      const { score } = before.page;
      const staff = score.parts[0]?.staves[1];
      const bar = staff?.bars[0];
      const cell = bar?.voices[0]?.cells[0];
      if (!staff || !bar || cell?.kind !== "notes" || !cell.notes[0] || !before.selected) {
        throw new Error("Missing the different notes in the two piano staves.");
      }
      const published: ReturnType<typeof now>[] = [];
      const stop = editor.subscribe(() => {
        const live = now(editor);
        if (live.page !== before.page) published.push(live);
      });
      try {
        await editor.perform({
          do: "click",
          click: {
            score,
            staff: staff.staff,
            measure: bar.measure,
            onset: "0",
            view: "staff",
            string: null,
            place: null,
            inside: null,
            note: mode === "missing tone" ? before.selected : cell.notes[0].note,
          },
        });
      } finally {
        stop();
      }
      expect(read).toHaveBeenCalledTimes(1);
      const after = now(editor);
      if (mode === "valid") {
        expect(after.page.staff).toBe(staff.staff);
        expect(after.selected).toBe(cell.notes[0].note);
        expect(after.range).toBeNull();
        expect(published.length).toBeGreaterThan(0);
        expect(published.every(({ range }) => range === null)).toBe(true);
      } else {
        expect(after.page).toBe(before.page);
        expect(after.range).toBe(before.range);
        expect(after.selected).toBe(before.selected);
        expect(published).toEqual([]);
      }
    } finally {
      rust.end();
    }
  },
);

test("off-page caret navigation publishes its projection with the old beat range already retired", async () => {
  const rust = startRust();
  try {
    const editor = new Editor(rust);
    const before = await tripletAtEdge(editor);
    expect(before.range?.kind).toBe("beats");
    const published: ReturnType<typeof now>[] = [];
    const stop = editor.subscribe(() => {
      const live = now(editor);
      if (live.page !== before.page) published.push(live);
    });
    try {
      await editor.perform({ do: "goto", bar: 17 });
    } finally {
      stop();
    }
    expect(currentStop(now(editor))).toMatchObject({ number: 17, onset: "0" });
    expect(published.length).toBeGreaterThan(0);
    expect(published.every(({ range }) => range === null)).toBe(true);
    expect(now(editor).page.score.revision).toBe(before.page.score.revision);
  } finally {
    rust.end();
  }
});

test("Enter retries a lost navigation read without writing through the selected beats", async () => {
  const rust = startRust();
  try {
    let failures = 0;
    const read = vi.fn(async (...args: Parameters<typeof rust.read>) => {
      if (failures > 0) {
        failures -= 1;
        throw new Error("No page reply");
      }
      return rust.read(...args);
    });
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, read, submit });
    const before = await tripletAtEdge(editor);
    expect(before.range?.kind).toBe("beats");
    submit.mockClear();
    read.mockClear();
    failures = 3;
    await editor.perform({ do: "goto", bar: 17 });
    expect(now(editor).problem?.kind).toBe("lost");
    expect(now(editor).range).toEqual(before.range);
    await editor.perform({ do: "confirm" });
    expect(read).toHaveBeenCalledTimes(4);
    expect(read.mock.calls[3]).toEqual(read.mock.calls[0]);
    expect(currentStop(now(editor)).number).toBe(17);
    expect(now(editor).problem).toBeNull();
    expect(now(editor).range).toBeNull();
    expect(submit).not.toHaveBeenCalled();
  } finally {
    rust.end();
  }
});
