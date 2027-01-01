import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { type Click, currentCell, currentStop, Editor, selectedNote, voiceNumbers } from "../src/editor/editor.ts";
import type { Page } from "../src/session/protocol.ts";
import { deferred, enterFret, state, structure } from "./guitar-test.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort;
beforeEach(() => {
  rust = startRust();
});
afterEach(() => rust.end());

async function addVoice(editor: Editor, voice: number) {
  const { draft, result } = await structure(editor, { do: "addVoice", staff: state(editor).page.staff, voice });
  expect(result).toEqual({ kind: "applied" });
  expect(editor.finishStructure(draft)).toBe(true);
}

function click(editor: Editor): Click {
  const current = state(editor);
  const stop = currentStop(current);
  return {
    score: current.page.score,
    staff: current.page.staff,
    measure: stop.measure,
    onset: stop.onset,
    view: "tab",
    inside: null,
    string: 1,
    place: null,
    note: current.selected,
  };
}

test("adding sparse voice 4 selects it once and switching slots is read-only", async () => {
  const submit = vi.fn(rust.submit);
  const editor = new Editor({ ...rust, submit });
  await editor.open("guitarDuo");
  const first = state(editor);
  const second = first.page.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing second guitar.");
  expect(await editor.selectTrack(second, first.page.score)).toBe(true);
  const before = state(editor);
  const preserved = selectedNote(before);
  expect(await editor.selectVoice(4, before)).toBe(false);
  await addVoice(editor, 4);
  const created = state(editor);
  expect(voiceNumbers(created)).toEqual([1, 4]);
  expect(created.page.voice).toBe(4);
  expect(await editor.selectVoice(1, created)).toBe(true);
  expect(selectedNote(state(editor))).toEqual(preserved);
  expect(await editor.selectVoice(4, state(editor))).toBe(true);
  expect(state(editor).page).toMatchObject({
    voice: 4,
    canUndo: true,
    score: { revision: created.page.score.revision },
  });
  expect(currentStop(state(editor))).toMatchObject({
    measure: currentStop(before).measure,
    onset: currentStop(before).onset,
  });
  expect(submit).toHaveBeenCalledTimes(1);
  await enterFret(editor, 5);
  const inserted = selectedNote(state(editor));
  expect(inserted?.midi).toBe(69);
  expect(await editor.selectVoice(1, state(editor))).toBe(true);
  await editor.perform({ do: "undo" });
  expect(state(editor).page.voice).toBe(4);
  expect(currentCell(state(editor)).kind).toBe("space");
  await editor.perform({ do: "undo" });
  expect(state(editor).page).toMatchObject({ staff: second, voice: 1, canRedo: true });
  expect(voiceNumbers(state(editor))).toEqual([1]);
  await editor.perform({ do: "redo" });
  expect(state(editor).page).toMatchObject({ staff: second, voice: 4, canRedo: true });
  expect(currentCell(state(editor)).kind).toBe("space");
  await editor.perform({ do: "redo" });
  expect(selectedNote(state(editor))).toEqual(inserted);
  expect(await editor.selectVoice(1, state(editor))).toBe(true);
  expect(selectedNote(state(editor))).toMatchObject({
    note: preserved?.note,
    midi: preserved?.midi,
    stop: preserved?.stop,
  });
});

test("a voice round trip retires delayed ink and refuses a foreign voice head before consuming a pending digit", async () => {
  const submit = vi.fn(rust.submit);
  const reading = deferred<void>();
  const release = deferred<void>();
  let hold = false;
  const editor = new Editor({
    ...rust,
    submit,
    read: async (session, request) => {
      if (hold) {
        hold = false;
        reading.resolve();
        await release.promise;
      }
      return rust.read(session, request);
    },
  });
  await editor.open("guitarDuo");
  const voiceOne = click(editor);
  await addVoice(editor, 4);
  await enterFret(editor, 5);
  const a = state(editor);
  const oldInk = click(editor);
  submit.mockClear();
  hold = true;
  const switching = editor.selectVoice(1, a);
  await reading.promise;
  expect(editor.voiceAvailable()).toBe(false);
  const delayed = editor.perform({ do: "digit", digit: 8 }, a.page.score);
  release.resolve();
  expect(await switching).toBe(true);
  await delayed;
  expect(await editor.selectVoice(4, state(editor))).toBe(true);
  await editor.perform({ do: "click", click: oldInk });
  await editor.perform({ do: "digit", digit: 9 }, a.page.score);
  expect(submit).not.toHaveBeenCalled();
  await editor.perform({ do: "digit", digit: 1 });
  const pending = state(editor);
  expect(await editor.selectVoice(1, pending)).toBe(false);
  await editor.perform({ do: "click", click: { ...voiceOne, score: pending.page.score } });
  expect(state(editor)).toBe(pending);
  expect(submit).not.toHaveBeenCalled();
  await editor.perform({ do: "cancel" });
});

test("local and off-window map changes pick the destination's numbered slot or voice 1", async () => {
  const read = vi.fn(rust.read);
  const editor = new Editor({ ...rust, read });
  await editor.open("guitarDuo");
  const each = state(editor).page.score.parts.map((part) => part.staves[0]?.staff);
  const [first, second] = each;
  if (!first || !second) throw new Error("Missing the two guitars.");
  await editor.perform({ do: "selectAllBars" });
  await editor.bars("duplicate");
  await addVoice(editor, 4);
  expect(await editor.selectTrack(second, state(editor).page.score)).toBe(true);
  expect(state(editor).page.voice).toBe(1);
  await addVoice(editor, 4);
  expect(await editor.selectTrack(first, state(editor).page.score)).toBe(true);
  expect(state(editor).page.voice).toBe(4);
  const source = state(editor).page.score;
  const available = deferred<void>();
  const unsubscribe = editor.overview.subscribe(() => {
    if (editor.overview.snapshot()?.status === "ready") available.resolve();
  });
  editor.overview.show(source, 1);
  await available.promise;
  unsubscribe();
  const point = editor.overview.snapshot()?.data?.measures.find(({ number }) => number === 17);
  if (!point) throw new Error("Missing off-window map point.");
  expect(await editor.goToMeasure(point, source, second)).toBe(true);
  expect(read.mock.calls.at(-1)?.[1]).toMatchObject({ staff: second, voice: 4 });
  expect(state(editor).page).toMatchObject({ staff: second, voice: 4 });
  expect(currentStop(state(editor)).number).toBe(17);
});

test.each(["omitted", "explicitly empty"] as const)(
  "a same-revision voice read with %s metadata carries local history and rejects a stop from another lane",
  async (metadata) => {
    let malformed = false;
    let cached = false;
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      const page = await rust.read(session, request);
      if (malformed) return { ...page, voice: 4 };
      if (cached) {
        const { clipboard: _clipboard, ...withoutClipboard } = page;
        return {
          ...withoutClipboard,
          ...(metadata === "explicitly empty" ? { clipboard: null } : {}),
          canUndo: false,
          lastOperation: null,
        };
      }
      return page;
    });
    const editor = new Editor({ ...rust, read });
    await editor.open("guitarDuo");
    await editor.bars("copy");
    await addVoice(editor, 4);
    const before: Page = state(editor).page;
    malformed = true;
    expect(await editor.selectVoice(1, state(editor))).toBe(false);
    expect(state(editor).page).toBe(before);
    malformed = false;
    cached = true;
    expect(await editor.selectVoice(1, state(editor))).toBe(true);
    expect(state(editor).page).toMatchObject({
      clipboard: before.clipboard,
      canUndo: true,
      lastOperation: before.lastOperation,
    });
  },
);

test.each(["read fails", "newer read", "different staff"])(
  "Redo keeps Rust's usable history page when the voice placement %s",
  async (scenario) => {
    let checking = false;
    const submit = vi.fn(rust.submit);
    const read = vi.fn<RustPort["read"]>(async (session, request) => {
      if (checking && request.voice === 4 && scenario === "read fails") throw new Error("The placement read failed.");
      const page = await rust.read(session, request);
      if (checking && request.voice === 4 && scenario === "newer read")
        return { ...page, score: { ...page.score, revision: String(BigInt(page.score.revision) + 1n) } };
      return page;
    });
    const editor = new Editor({ ...rust, submit, read });
    await editor.open("guitarDuo");
    const first = state(editor).page.staff;
    const second = state(editor).page.score.parts[1]?.staves[0]?.staff;
    if (!second) throw new Error("Missing second staff.");
    await addVoice(editor, 4);
    await editor.perform({ do: "undo" });
    if (scenario === "different staff") expect(await editor.selectTrack(second, state(editor).page.score)).toBe(true);
    const before = state(editor);
    submit.mockClear();
    read.mockClear();
    checking = true;
    await editor.perform({ do: "redo" });
    expect(submit).toHaveBeenCalledTimes(1);
    expect(submit.mock.calls[0]?.[0].action).toEqual({ do: "redo" });
    expect(state(editor).page).toMatchObject({
      staff: scenario === "different staff" ? second : first,
      voice: 1,
      canRedo: false,
      score: { revision: String(BigInt(before.page.score.revision) + 1n) },
    });
    expect(currentStop(state(editor)).measure).toBe(currentStop(before).measure);
    expect(read).toHaveBeenCalledTimes(scenario === "different staff" ? 0 : 1);
  },
);

test.each([1, 4])(
  "changing tracks from voice %i keeps the two-bar selection and applies the next bar action there",
  async (voice) => {
    const submit = vi.fn(rust.submit);
    const editor = new Editor({ ...rust, submit });
    await editor.open("guitarDuo");
    const second = state(editor).page.score.parts[1]?.staves[0]?.staff;
    if (!second) throw new Error("Missing destination staff.");
    if (voice === 4) await addVoice(editor, 4);
    await editor.perform({ do: "extendBars", by: 1 });
    const source = state(editor);
    expect(source.range).toMatchObject({ kind: "bars", anchor: { number: 1 }, focus: { number: 2 } });
    expect(await editor.selectTrack(second, source.page.score)).toBe(true);
    expect(state(editor).page).toMatchObject({ staff: second, voice: 1 });
    expect(state(editor).range).toBe(source.range);
    await editor.bars("copy");
    expect(state(editor).page.clipboard?.count).toBe(2);
    expect(submit.mock.calls.at(-1)?.[0].action).toMatchObject({
      do: "bars",
      command: "copy",
      from: { number: 1 },
      to: { number: 2 },
    });
  },
);

test("a voice-4 beat selection is retired when the destination track falls back to voice 1", async () => {
  const editor = new Editor(rust);
  await editor.open("guitarDuo");
  const second = state(editor).page.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing destination staff.");
  await addVoice(editor, 4);
  await enterFret(editor, 5);
  await editor.perform({ do: "time", by: 1 });
  await enterFret(editor, 7);
  await editor.perform({ do: "time", by: -1 });
  await editor.perform({ do: "extendBeats", by: 1 });
  const source = state(editor);
  expect(source.range?.kind).toBe("beats");
  expect(await editor.selectTrack(second, source.page.score)).toBe(true);
  expect(state(editor).page).toMatchObject({ staff: second, voice: 1 });
  expect(state(editor).range ?? null).toBeNull();
});
