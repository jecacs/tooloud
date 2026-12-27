import { afterEach, expect, test, vi } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { OVERVIEW_WAIT_MS } from "../src/editor/score-overview.ts";
import { sectionDirection, writtenBarWindows } from "../src/editor/section-navigation.ts";
import type { Overview, OverviewCall } from "../src/session/overview.ts";
import type { Page, SessionPort } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort | undefined;
afterEach(() => {
  vi.useRealTimers();
  rust?.end();
  rust = undefined;
});

function state(editor: Editor) {
  const value = editor.state();
  if (!value) throw new Error("Missing open score.");
  return value;
}

function bar(editor: Editor, number: number) {
  const point = state(editor).page.score.measures.find((point) => point.number === number);
  if (!point) throw new Error(`Bar ${number} is outside the sheet.`);
  return point;
}

function record(overrides: (port: RustPort) => Partial<SessionPort> = () => ({})) {
  const port = startRust();
  rust = port;
  const patched = overrides(port);
  const read = vi.fn(patched.read ?? port.read);
  const overview = vi.fn(patched.overview ?? port.overview);
  const submit = vi.fn(port.submit);
  const editor = new Editor({ ...port, ...patched, read, overview, submit });
  return { editor, read, overview, submit };
}

async function go(editor: Editor, number: number) {
  await editor.perform({ do: "goto", bar: number });
  expect(currentStop(state(editor)).number).toBe(number);
}

async function mark(editor: Editor, number: number, label = "Part") {
  await go(editor, number);
  const draft = editor.beginSection(state(editor));
  if (!draft) throw new Error(`The section draft for bar ${number} did not open.`);
  expect(await editor.applySection(draft, label)).toEqual({ kind: "applied" });
  expect(editor.finishSection(draft)).toBe(true);
}

const key = {
  key: "ArrowRight",
  altKey: true,
  ctrlKey: true,
  metaKey: false,
  shiftKey: false,
  repeat: false,
  defaultPrevented: false,
};

test("only Control+Alt or Command+Option admit an unhandled horizontal arrow", () => {
  expect(sectionDirection(key, false)).toBe(1);
  expect(sectionDirection({ ...key, key: "ArrowLeft" }, false)).toBe(-1);
  const mac = { ...key, ctrlKey: false, metaKey: true };
  expect(sectionDirection(mac, true)).toBe(1);
  expect(sectionDirection({ ...mac, key: "ArrowLeft" }, true)).toBe(-1);
  expect(sectionDirection(mac, false)).toBeNull();
  expect(sectionDirection(key, true)).toBeNull();
  for (const change of [
    { shiftKey: true },
    { metaKey: true },
    { altKey: false },
    { ctrlKey: false },
    { key: "ArrowDown" },
    { repeat: true },
    { defaultPrevented: true },
    { isComposing: true },
    { nativeEvent: { isComposing: true } },
  ]) {
    expect(sectionDirection({ ...key, ...change }, false)).toBeNull();
  }
  expect(sectionDirection({ ...mac, ctrlKey: true }, true)).toBeNull();
});

test("a local marker requires no read and a successful jump clears an existing range", async () => {
  const { editor, overview, read, submit } = record();
  await editor.open("guitarDuo");
  await mark(editor, 1);
  await mark(editor, 5);
  await mark(editor, 17);
  await go(editor, 1);
  const score = state(editor).page.score;
  const staff = score.parts[1]?.staves[0]?.staff;
  if (!staff) throw new Error("Missing Guitar 2.");
  expect(await editor.selectTrack(staff, score)).toBe(true);
  await editor.selectBars(bar(editor, 1), bar(editor, 2), score);
  read.mockClear();
  submit.mockClear();

  const first = state(editor);
  await expect(editor.jumpSection(first, -1)).resolves.toBe(false);
  expect(state(editor)).toBe(first);
  await expect(editor.jumpSection(first, 1)).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ number: 5, onset: "0" });
  expect(state(editor).range).toBeNull();
  expect(read).not.toHaveBeenCalled();
  expect(overview).not.toHaveBeenCalled();

  await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ number: 17, onset: "0" });
  expect(state(editor).page.staff).toBe(staff);
  expect(overview).toHaveBeenCalledWith(
    { session: score.session, revision: score.revision, first: 17, count: 4 },
    expect.any(AbortSignal),
  );
  expect(read).toHaveBeenCalledOnce();
  expect(editor.overview.snapshot()).toBeNull();
  await expect(editor.jumpSection(state(editor), -1)).resolves.toBe(true);
  expect(currentStop(state(editor))).toMatchObject({ number: 5, onset: "0" });
  expect(state(editor).page.staff).toBe(staff);
  expect(state(editor).page.score.revision).toBe(score.revision);
  expect(submit).not.toHaveBeenCalled();
  expect(editor.playback().phase).toBe("idle");
});

test("bounded reads enumerate written bars in both directions across more than one summary", async () => {
  const { editor } = record();
  await editor.open("guitarDuo");
  const page = state(editor).page.score;
  const part = page.parts[0];
  if (!part) throw new Error("Missing seed track.");
  const score = {
    ...page,
    parts: Array.from({ length: 32 }, (_, index) => ({ ...part, part: `part-${index}` })),
    measureCount: 400,
  };
  const makeSummary = ({ session, revision, first, count }: OverviewCall): Overview => ({
    session,
    revision,
    measureCount: score.measureCount,
    measures: Array.from({ length: count }, (_, index) => ({ number: first + index, measure: `m${first + index}` })),
    parts: [],
  });
  const check = async (windowFirst: number, origin: number, limit: number, expected: number[][]) => {
    const window = {
      ...score,
      measures: score.measures.map((bar, index) => ({ ...bar, number: windowFirst + index })),
    };
    const read = vi.fn(async (call: OverviewCall) => makeSummary(call));
    const numbers: number[] = [];
    for await (const { bars } of writtenBarWindows(window, origin, limit, read)) {
      numbers.push(...bars.map(({ number }) => number));
    }
    const direction = Math.sign(limit - origin);
    expect(numbers).toEqual(
      Array.from({ length: Math.abs(limit - origin) }, (_, index) => origin + (index + 1) * direction),
    );
    expect(read.mock.calls.map(([{ first, count }]) => [first, count])).toEqual(expected);
  };
  await check(1, 1, 400, [
    [17, 128],
    [145, 128],
    [273, 128],
  ]);
  await check(385, 400, 1, [
    [257, 128],
    [129, 128],
    [1, 128],
  ]);
});

test("unmarked sections and unfinished input leave the acknowledged selection alone", async () => {
  const { editor, overview, read } = record();
  await editor.open("guitarDuo");
  await editor.selectBars(bar(editor, 1), bar(editor, 2), state(editor).page.score);
  const before = state(editor);
  await expect(editor.jumpSection(before, 1)).resolves.toBe(false);
  expect(state(editor)).toBe(before);
  expect(read).not.toHaveBeenCalled();
  await expect(editor.selectSection(bar(editor, 1), before.page.score)).resolves.toBe(false);
  expect(state(editor)).toBe(before);
  overview.mockClear();

  await editor.perform({ do: "cancel" });
  const pending = editor.perform({ do: "digit", digit: 2 });
  await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
  await pending;
  expect(state(editor).typed).toBe("2");
  await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
  expect(state(editor).typed).toBe("2");
  await editor.perform({ do: "cancel" });
  const draft = editor.beginSection(state(editor));
  if (!draft) throw new Error("Missing section draft.");
  await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
  expect(editor.finishSection(draft)).toBe(true);
  expect(overview).not.toHaveBeenCalled();
});

function expectProjectionReads(
  calls: readonly Parameters<SessionPort["read"]>[],
  before: ReturnType<typeof state>,
  windows: readonly [first: number, count: number][],
) {
  expect(calls).toEqual(
    windows.map(([first, count]) => [
      before.page.score.session,
      expect.objectContaining({ first, count, staff: before.page.staff, caret: { number: first, onset: "first" } }),
    ]),
  );
}

test("a real marker at the first offscreen bar selects exactly the visible part of its preceding section", async () => {
  const { editor, read } = record();
  await editor.open("longGuitar");
  await mark(editor, 1, "Opening");
  await mark(editor, 17, "Boundary");
  await go(editor, 1);
  const before = state(editor);
  read.mockClear();

  await expect(editor.selectSection(bar(editor, 1), before.page.score)).resolves.toBe(true);
  expect(state(editor).range).toMatchObject({ anchor: { number: 1 }, focus: { number: 16 } });
  expect(state(editor).page).toBe(before.page);
  expect(currentStop(state(editor))).toBe(currentStop(before));
  expectProjectionReads(read.mock.calls, before, [[17, 1]]);
});

test("an invented marker immediately outside the sheet cannot end a selected section", async () => {
  const { editor, read } = record((port) => ({
    overview: async (call) => {
      const summary = await port.overview(call);
      return {
        ...summary,
        measures: summary.measures.map((point) => (point.number === 17 ? { ...point, section: "Invented" } : point)),
      };
    },
  }));
  await editor.open("longGuitar");
  await mark(editor, 1, "Opening");
  await editor.selectBars(bar(editor, 2), bar(editor, 3), state(editor).page.score);
  const before = state(editor);
  expect(before.page.score.measures.at(-1)?.number).toBe(16);
  read.mockClear();

  await expect(editor.selectSection(bar(editor, 1), before.page.score)).resolves.toBe(false);
  expect(state(editor).range).toBe(before.range);
  expect(state(editor).page).toBe(before.page);
  expect(currentStop(state(editor))).toBe(currentStop(before));
  expectProjectionReads(read.mock.calls, before, [[17, 1]]);
});

test.each(["alter", "omit"] as const)(
  "%s a marker beyond the first checked page and refuse the claimed range",
  async (change) => {
    const { editor, read } = record((port) => ({
      overview: async (call) => {
        const summary = await port.overview(call);
        return {
          ...summary,
          measures: summary.measures.map((point) => {
            if (point.number !== 33) return point;
            const { number, measure } = point;
            return change === "alter" ? { number, measure, section: "Altered" } : { number, measure };
          }),
        };
      },
    }));
    await editor.open("longGuitar");
    await mark(editor, 1, "Opening");
    await mark(editor, 33, "Boundary");
    await mark(editor, 65, "Later marker");
    await go(editor, 1);
    await editor.selectBars(bar(editor, 2), bar(editor, 3), state(editor).page.score);
    const before = state(editor);
    read.mockClear();

    await expect(editor.selectSection(bar(editor, 1), before.page.score)).resolves.toBe(false);
    expect(state(editor).range).toBe(before.range);
    expect(state(editor).page).toBe(before.page);
    expect(currentStop(state(editor))).toBe(currentStop(before));
    expectProjectionReads(read.mock.calls, before, [
      [17, 16],
      [33, change === "alter" ? 1 : 16],
    ]);
  },
);

test("range selection accepts exactly 64 bars, verifies the offscreen end and refuses an oversized section", async () => {
  const { editor, overview, read, submit } = record();
  await editor.open("longGuitar");
  await mark(editor, 1, "Opening");
  await mark(editor, 65, "Middle");
  await mark(editor, 130, "After 65 bars");
  await mark(editor, 239, "Closing");

  await go(editor, 1);
  let before = state(editor);
  read.mockClear();
  submit.mockClear();
  await expect(editor.selectSection(bar(editor, 1), before.page.score)).resolves.toBe(true);
  expect(state(editor).range).toMatchObject({ anchor: { number: 1 }, focus: { number: 64 } });
  expectProjectionReads(read.mock.calls, before, [
    [17, 16],
    [33, 16],
    [49, 16],
    [65, 1],
  ]);
  expect(state(editor).page).toBe(before.page);
  expect(currentStop(state(editor))).toBe(currentStop(before));

  await go(editor, 65);
  await editor.selectBars(bar(editor, 65), bar(editor, 66), state(editor).page.score);
  before = state(editor);
  read.mockClear();
  await expect(editor.selectSection(bar(editor, 65), before.page.score)).resolves.toBe(false);
  expect(state(editor).range).toBe(before.range);
  expect(state(editor).barNotice).toBe("Select up to 64 bars.");
  expectProjectionReads(read.mock.calls, before, [
    [73, 16],
    [89, 16],
    [105, 16],
    [121, 9],
  ]);

  await go(editor, 239);
  before = state(editor);
  expect(before.page.score.measures.at(-1)?.number).toBeLessThan(256);
  read.mockClear();
  overview.mockClear();
  await expect(editor.selectSection(bar(editor, 239), before.page.score)).resolves.toBe(true);
  expect(state(editor).range).toMatchObject({ anchor: { number: 239 }, focus: { number: 256 } });
  expectProjectionReads(read.mock.calls, before, [[247, 10]]);
  expect(state(editor).page).toBe(before.page);
  expect(overview.mock.calls[0]?.[0]).toMatchObject({
    first: (before.page.score.measures.at(-1)?.number ?? 0) + 1,
  });
  expect(submit).not.toHaveBeenCalled();
  expect(editor.playback().phase).toBe("idle");

  await mark(editor, 256, "Last");
  before = state(editor);
  read.mockClear();
  overview.mockClear();
  await expect(editor.selectSection(bar(editor, 256), before.page.score)).resolves.toBe(true);
  expect(state(editor).range).toMatchObject({ anchor: { number: 256 }, focus: { number: 256 } });
  const last = state(editor);
  await expect(editor.jumpSection(last, 1)).resolves.toBe(false);
  expect(state(editor)).toBe(last);
  expect(read).not.toHaveBeenCalled();
  expect(overview).not.toHaveBeenCalled();
});

test("failed, mismatched and malformed independent results cannot move the caret or clear a range", async () => {
  let summaryChange = (data: Overview): Overview => data;
  let pageChange = (page: Page): Page => page;
  const { editor, read, submit } = record((port) => ({
    overview: async (call) => summaryChange(await port.overview(call)),
    read: async (session, request) => pageChange(await port.read(session, request)),
  }));
  await editor.open("guitarDuo");
  await mark(editor, 17);
  await go(editor, 1);
  await editor.selectBars(bar(editor, 1), bar(editor, 2), state(editor).page.score);
  const before = state(editor);
  read.mockClear();
  submit.mockClear();
  for (const alter of [
    (summary: Overview) => ({ ...summary, session: "another" }),
    (summary: Overview) => ({ ...summary, revision: "0" }),
    (summary: Overview) => ({ ...summary, parts: [...summary.parts].reverse() }),
    (summary: Overview) => ({ ...summary, measures: summary.measures.slice(1) }),
    (summary: Overview) => ({
      ...summary,
      measures: summary.measures.map((point) => ({ ...point, measure: bar(editor, 1).measure })),
    }),
    (summary: Overview) => ({
      ...summary,
      measures: summary.measures.map((point) => ({ ...point, section: "bad\nlabel" })),
    }),
    () => {
      throw new Error("Overview read failed.");
    },
  ]) {
    summaryChange = alter;
    await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
    expect(state(editor).page).toBe(before.page);
    expect(state(editor).range).toBe(before.range);
  }
  expect(read).not.toHaveBeenCalled();

  summaryChange = (data) => data;
  const transformTarget = (page: Page, change: { section?: string; measure?: string }): Page => ({
    ...page,
    score: {
      ...page.score,
      measures: page.score.measures.map((point) => (point.number === 17 ? { ...point, ...change } : point)),
    },
  });
  for (const alter of [
    (page: Page) => transformTarget(page, { section: "Wrong label" }),
    (page: Page) => transformTarget(page, { measure: "wrong measure" }),
    (page: Page) => ({ ...page, caret: 0 }),
    (page: Page) => ({ ...page, score: { ...page.score, revision: "0" } }),
    () => {
      throw new Error("Score page read failed.");
    },
  ]) {
    pageChange = alter;
    await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
    expect(state(editor).page).toBe(before.page);
    expect(state(editor).range).toBe(before.range);
    expect(currentStop(state(editor))).toBe(currentStop(before));
  }
  expect(submit).not.toHaveBeenCalled();
});

function deferred() {
  let release!: () => void;
  const promise = new Promise<void>((ready) => {
    release = ready;
  });
  return { promise, release };
}

test("cancelling while a checked section page is delayed retires the rest of the selection", async () => {
  const arrived = deferred();
  const reply = deferred();
  const { editor, read } = record((port) => ({
    read: async (session, request) => {
      const page = await port.read(session, request);
      if (request.first === 33 && request.count === 16) {
        arrived.release();
        await reply.promise;
      }
      return page;
    },
  }));
  await editor.open("longGuitar");
  await mark(editor, 1, "Opening");
  await mark(editor, 65, "Boundary");
  await go(editor, 1);
  await editor.selectBars(bar(editor, 2), bar(editor, 3), state(editor).page.score);
  const before = state(editor);
  read.mockClear();
  const selecting = editor.selectSection(bar(editor, 1), before.page.score);
  await arrived.promise;
  expect(state(editor)).toBe(before);
  await editor.perform({ do: "cancel" });
  const cancelled = state(editor);
  expect(cancelled.range).toBeNull();

  reply.release();
  await expect(selecting).resolves.toBe(false);
  expect(state(editor)).toBe(cancelled);
  expectProjectionReads(read.mock.calls, before, [
    [17, 16],
    [33, 16],
  ]);
});

test.each(["movement", "revision", "session"] as const)(
  "a delayed summary drops after a change of %s",
  async (change) => {
    const arrived = deferred();
    const reply = deferred();
    const { editor, overview, read } = record((port) => ({
      overview: async (call) => {
        const summary = await port.overview(call);
        arrived.release();
        await reply.promise;
        return summary;
      },
    }));
    await editor.open("guitarDuo");
    await mark(editor, 17);
    await go(editor, 1);
    read.mockClear();
    const move = editor.jumpSection(state(editor), 1);
    await arrived.promise;
    await expect(editor.jumpSection(state(editor), 1)).resolves.toBe(false);
    expect(overview).toHaveBeenCalledOnce();
    if (change === "movement") await go(editor, 2);
    if (change === "revision") await mark(editor, 1, "New marker");
    if (change === "session") await editor.open("guitar");
    const after = state(editor);
    reply.release();
    await expect(move).resolves.toBe(false);
    expect(state(editor)).toBe(after);
    expect(read).not.toHaveBeenCalled();
  },
);

test("a delayed placement cannot supersede a newer caret and a timed-out summary is aborted", async () => {
  const response = deferred();
  const arrived = deferred();
  let blockPlacement = false;
  let blockSummary = false;
  let signal: AbortSignal | undefined;
  const { editor } = record((port) => ({
    overview: (call, abort) => {
      signal = abort;
      return blockSummary ? new Promise<Overview>(() => {}) : port.overview(call);
    },
    read: async (session, request) => {
      const page = await port.read(session, request);
      if (blockPlacement) {
        arrived.release();
        await response.promise;
      }
      return page;
    },
  }));
  await editor.open("guitarDuo");
  await mark(editor, 17);
  await go(editor, 1);
  blockPlacement = true;
  const move = editor.jumpSection(state(editor), 1);
  await arrived.promise;
  await go(editor, 2);
  const from = state(editor);
  response.release();
  await expect(move).resolves.toBe(false);
  expect(state(editor)).toBe(from);

  vi.useFakeTimers();
  blockSummary = true;
  const late = editor.jumpSection(state(editor), 1);
  await vi.advanceTimersByTimeAsync(OVERVIEW_WAIT_MS);
  await expect(late).resolves.toBe(false);
  expect(signal?.aborted).toBe(true);
  expect(currentStop(state(editor))).toBe(currentStop(from));
});
