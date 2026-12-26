import type { ScoreWindow } from "@too-loud/notation-adapter";
import { afterEach, expect, test, vi } from "vitest";
import { currentStop, Editor } from "../src/editor/editor.ts";
import { OVERVIEW_WAIT_MS, ScoreOverview } from "../src/editor/score-overview.ts";
import type { Overview, OverviewCall } from "../src/session/overview.ts";
import type { BarPoint, Page, PageRequest, SessionPort } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort | undefined;
afterEach(() => {
  vi.useRealTimers();
  rust?.end();
  rust = undefined;
});

const windowRequest: PageRequest = {
  first: 1,
  count: 16,
  staff: null,
  voice: 1,
  step: { base: "quarter", dots: 0, tuplet: null },
  caret: null,
};

const silent = { pitches: 0, percussion: 0, rests: 0 };

function point(points: readonly BarPoint[] | undefined, number: number): BarPoint {
  const target = points?.find((bar) => bar.number === number);
  if (!target) throw new Error(`Missing bar ${number}.`);
  return target;
}

function staff(score: ScoreWindow, index: number): string {
  const target = score.parts[index]?.staves[0]?.staff;
  if (!target) throw new Error(`Missing track ${index + 1}.`);
  return target;
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((ready) => {
    resolve = ready;
  });
  return { promise, resolve };
}

function start() {
  rust = startRust();
  return rust;
}

function recorder(port: RustPort, overrides?: Partial<SessionPort>) {
  const read = vi.fn(overrides?.read ?? port.read);
  const submit = vi.fn(port.submit);
  const overview = vi.fn<NonNullable<SessionPort["overview"]>>(overrides?.overview ?? port.overview);
  const editor = new Editor({ ...port, ...overrides, read, submit, overview });
  const state = () => {
    const current = editor.state();
    if (!current) throw new Error("Missing editing score.");
    return current;
  };
  const load = async () => {
    const before = state();
    editor.overview.show(before.page.score, 1);
    await expect.poll(() => editor.overview.snapshot()?.status).toBe("ready");
    expect(state()).toBe(before);
    const data = editor.overview.snapshot()?.data;
    if (!data) throw new Error("Missing verified overview.");
    return data;
  };
  return { editor, state, load, read, submit, overview };
}

test("the real overview projects 256 bars, clamps the right edge and refuses invalid or retired requests", async () => {
  const port = start();
  const { score } = await port.open("longGuitar", windowRequest);
  const { session, revision } = score;
  const call = { session, revision, first: 1, count: 256 } as const;
  const summary = await port.overview(call);
  expect(summary).toMatchObject({ session, revision, measureCount: 256 });
  expect(summary.measures.map(({ number }) => number)).toEqual(Array.from({ length: 256 }, (_, i) => i + 1));
  expect(summary.parts[0]?.part).toBe(score.parts[0]?.part);
  expect(summary.parts[0]?.bars).toHaveLength(256);
  expect(summary.parts[0]?.bars[0]).toEqual({ pitches: 6, percussion: 0, rests: 1 });
  expect(summary.parts[0]?.bars[255]).toEqual({ pitches: 4, percussion: 0, rests: 0 });
  const tail = await port.overview({ ...call, first: 256 });
  expect(tail.measures).toEqual([point(summary.measures, 256)]);
  const tailPage = await port.read(session, { ...windowRequest, caret: { number: 256, onset: "first" } });
  expect(tailPage.score.measures.at(-1)).toMatchObject(point(summary.measures, 256));
  for (const range of [{ first: 0 }, { first: 257 }, { count: 0 }, { count: 257 }]) {
    await expect(port.overview({ ...call, ...range })).rejects.toMatchObject({ reason: "overviewRange" });
  }
  await expect(port.overview({ ...call, revision: String(BigInt(revision) + 1n) })).rejects.toMatchObject({
    reason: "staleRevision",
  });
  expect(await port.overview(call)).toEqual(summary);
  await port.open("guitarDuo", windowRequest);
  await expect(port.overview(call)).rejects.toMatchObject({ reason: "closedSession" });
});

test("a ready summary jumps the same revision from 1 to 17 to 256 with one 16-bar read per jump", async () => {
  const { editor, state, load, read, submit, overview } = recorder(start());
  await editor.open("longGuitar");
  const before = state();
  expect(currentStop(before).number).toBe(1);
  expect(overview).not.toHaveBeenCalled();
  const { measures } = await load();
  const bar17 = point(measures, 17);
  await expect(editor.goToMeasure({ ...bar17, measure: "unknown" }, before.page.score)).resolves.toBe(false);
  expect(read).not.toHaveBeenCalled();

  await expect(editor.goToMeasure(bar17, before.page.score)).resolves.toBe(true);
  const middle = state();
  expect(currentStop(middle)).toMatchObject({ ...bar17, onset: "0" });
  expect(middle.page.score.measures.map(({ number }) => number)).toEqual(Array.from({ length: 16 }, (_, i) => 9 + i));
  editor.overview.show(middle.page.score, 1);
  await expect(editor.goToMeasure(point(measures, 256), middle.page.score)).resolves.toBe(true);
  expect(currentStop(state())).toMatchObject({ ...point(measures, 256), onset: "0" });
  expect(state().page.score.measures.map(({ number }) => number)).toEqual(
    Array.from({ length: 16 }, (_, i) => 241 + i),
  );
  expect(state().page.score.revision).toBe(before.page.score.revision);
  expect(read.mock.calls.map(([, request]) => [request.first, request.count])).toEqual([
    [9, 16],
    [241, 16],
  ]);
  expect(overview).toHaveBeenCalledTimes(1);
  expect(submit).not.toHaveBeenCalled();
});

test("one read switches directly to guitar 2 at bar 20 and keeps the accepted overlays and history", async () => {
  const port = start();
  const overlay = {
    project: { id: "2", dirty: false },
    clipboard: { token: "0123456789abcdef0123456789abcdef", count: 2 },
    songMetadata: { title: "Open strings", artist: "Duo", author: "Composer" },
    constantQuarterTempo: "120",
    lastOperation: "0123456789abcdef0123456789abcdef",
    canUndo: true,
    canRedo: true,
  } as const;
  const { editor, state, load, read, submit, overview } = recorder(port, {
    open: async (score, request) => ({ ...(await port.open(score, request)), ...overlay }),
  });
  await editor.open("guitarDuo");
  const before = state();
  const live = before.page.score;
  const track = staff(live, 1);
  const summary = await load();
  expect(summary.parts.map(({ bars }) => bars[0]?.pitches)).toEqual([1, 2]);
  expect(summary.parts.map(({ bars }) => bars[19])).toEqual([silent, silent]);
  await editor.selectBars(point(live.measures, 1), point(live.measures, 2), live);
  await expect(editor.goToMeasure(point(summary.measures, 20), live, track)).resolves.toBe(true);
  expect(read.mock.calls).toEqual([
    [live.session, { ...windowRequest, first: 5, staff: track, caret: { number: 20, onset: "first" } }],
  ]);
  expect(state()).toMatchObject({ range: null, page: { ...overlay, staff: track, voice: 1 } });
  expect(currentStop(state())).toMatchObject({ ...point(summary.measures, 20), event: null });
  expect(state().page.score.parts.map(({ part }) => part)).toEqual(live.parts.map(({ part }) => part));
  editor.overview.show(state().page.score, 1);
  expect(overview).toHaveBeenCalledTimes(1);
  expect(submit).not.toHaveBeenCalled();
});

test("a queued unfinished fret or a malformed page leaves the caret, range and project in place", async () => {
  const port = start();
  let alter = (page: Page) => page;
  const { editor, state, load, read, submit } = recorder(port, {
    read: async (session, request) => alter(await port.read(session, request)),
  });
  await editor.open("guitarDuo");
  const live = state().page.score;
  const bar20 = point((await load()).measures, 20);
  const track = staff(live, 1);
  const entry = editor.perform({ do: "digit", digit: 2 });
  const duringEntry = editor.goToMeasure(bar20, live, track);
  await entry;
  await expect(duringEntry).resolves.toBe(false);
  expect(state().typed).toBe("2");
  expect(read).not.toHaveBeenCalled();
  await editor.perform({ do: "cancel" });
  await editor.selectBars(point(live.measures, 1), point(live.measures, 2), live);
  const before = state();

  const variants = [
    (page: Page) => ({ ...page, staff: before.page.staff }),
    (page: Page) => ({ ...page, voice: 2 }),
    (page: Page) => ({ ...page, caret: 0 }),
    (page: Page) => ({ ...page, stops: page.stops.slice(1) }),
    (page: Page) => ({ ...page, score: { ...page.score, revision: `${live.revision}1` } }),
    (page: Page) => ({ ...page, score: { ...page.score, parts: [...page.score.parts].reverse() } }),
    (page: Page) => ({ ...page, score: { ...page.score, measures: page.score.measures.slice(1) } }),
    (page: Page) => ({
      ...page,
      score: {
        ...page.score,
        measures: page.score.measures.map((bar, i) => (i === 0 ? { ...bar, measure: "wrong" } : bar)),
      },
    }),
  ];
  for (const variant of variants) {
    alter = variant;
    await expect(editor.goToMeasure(bar20, live, track)).resolves.toBe(false);
    expect(state().page).toBe(before.page);
    expect(state().range).toBe(before.range);
    expect(currentStop(state())).toBe(currentStop(before));
  }
  expect(read).toHaveBeenCalledTimes(variants.length);
  expect(submit).not.toHaveBeenCalled();
});

test("a delayed overview from a replaced score never authorizes a jump", async () => {
  const port = start();
  const received = deferred<Overview>();
  const release = deferred<void>();
  const { editor, state, read, overview } = recorder(port, {
    overview: async (call) => {
      const answer = await port.overview(call);
      if (answer.measureCount === 256) {
        received.resolve(answer);
        await release.promise;
      }
      return answer;
    },
  });
  await editor.open("longGuitar");
  const original = state().page.score;
  editor.overview.show(original, 1);
  const stale = await received.promise;
  await editor.open("guitarDuo");
  expect(editor.overview.snapshot()).toBeNull();
  const before = state();
  editor.overview.show(before.page.score, 1);
  expect(overview).toHaveBeenCalledTimes(1);
  release.resolve();
  await expect.poll(() => editor.overview.snapshot()?.status).toBe("ready");
  expect(editor.overview.snapshot()?.data?.session).toBe(before.page.score.session);
  const bar20 = point(stale.measures, 20);
  await expect(editor.goToMeasure(bar20, original)).resolves.toBe(false);
  expect(read).not.toHaveBeenCalled();
  expect(state().page).toBe(before.page);
  expect(currentStop(state()).number).toBe(1);
});

function synthetic(): ScoreWindow {
  return {
    session: "session",
    revision: "1",
    measureCount: 700,
    measures: Array.from({ length: 16 }, (_, index) => ({ number: index + 1, measure: `m${index + 1}`, meter: null })),
    parts: Array.from({ length: 32 }, (_, index) => ({
      part: `p${index}`,
      instrument: { kind: "pitched" },
      staves: [{ staff: `staff${index}`, bars: [] }],
    })),
  };
}

function summary(call: OverviewCall, score: ScoreWindow): Overview {
  const length = Math.min(call.count, score.measureCount - call.first + 1);
  return {
    session: call.session,
    revision: call.revision,
    measureCount: score.measureCount,
    measures: Array.from({ length }, (_, i) => ({ number: call.first + i, measure: `m${call.first + i}` })),
    parts: score.parts.map(({ part }) => ({ part, bars: Array.from({ length }, () => silent) })),
  };
}

function controllerFixture() {
  let score = synthetic();
  const held: { call: OverviewCall; reply: ReturnType<typeof deferred<Overview>>; signal?: AbortSignal }[] = [];
  const overview = vi.fn<NonNullable<SessionPort["overview"]>>((call, signal) => {
    const reply = deferred<Overview>();
    held.push({ call, reply, ...(signal ? { signal } : {}) });
    return reply.promise;
  });
  const model = new ScoreOverview({ overview }, () => score);
  const finish = (index: number, alter = (data: Overview) => data) => {
    const request = held[index];
    if (!request) throw new Error(`Missing overview request ${index}.`);
    request.reply.resolve(alter(summary(request.call, score)));
  };
  const show = (first = 1) => model.show(score, first);
  return {
    model,
    overview,
    held,
    finish,
    show,
    score: () => score,
    replace: (next: ScoreWindow) => {
      score = next;
      model.refresh();
    },
  };
}

test("only the latest bounded chunk runs after a delayed request, even after a revision change", async () => {
  const { model, overview, finish, show, score, replace } = controllerFixture();
  show();
  show(129);
  replace({ ...score(), revision: "2" });
  show(257);
  show(641);
  show(641);
  expect(overview.mock.calls.map(([call]) => [call.first, call.count])).toEqual([[1, 128]]);
  finish(0);
  await expect
    .poll(() => overview.mock.calls.map(([call]) => [call.first, call.count]))
    .toEqual([
      [1, 128],
      [641, 128],
    ]);
  expect(model.snapshot()).toMatchObject({ revision: "2", first: 641, status: "loading", data: null });
  const last = { number: 700, measure: "m700" };
  expect(model.target(score(), "staff0", last)).toBeNull();
  finish(1);
  await expect.poll(() => model.snapshot()?.status).toBe("ready");
  expect(model.snapshot()?.data?.measures).toHaveLength(60);
  expect(model.target(score(), "staff0", last)).toBe(model.snapshot()?.data);
  model.hide();
  expect(model.target(score(), "staff0", last)).toBeNull();
});

test("an overview that never arrives is bounded and retry does not admit its late response", async () => {
  vi.useFakeTimers();
  const { model, overview, held, finish, show } = controllerFixture();
  show();
  await vi.advanceTimersByTimeAsync(OVERVIEW_WAIT_MS);
  expect(held[0]?.signal?.aborted).toBe(true);
  expect(model.snapshot()).toMatchObject({ status: "error", data: null });
  show();
  expect(overview).toHaveBeenCalledTimes(1);
  model.retry();
  model.retry();
  expect(overview).toHaveBeenCalledTimes(2);
  finish(0);
  await vi.advanceTimersByTimeAsync(0);
  expect(model.snapshot()).toMatchObject({ status: "loading", data: null });
  finish(1);
  await vi.advanceTimersByTimeAsync(0);
  expect(model.snapshot()?.status).toBe("ready");
});

test("a replaced navigation receipt cannot install even when its ordinary page reply is correct", async () => {
  const port = start();
  const received = deferred<void>();
  const release = deferred<void>();
  const { editor, state, load, read, submit } = recorder(port, {
    read: async (session, request) => {
      const reply = await port.read(session, request);
      received.resolve();
      await release.promise;
      return reply;
    },
  });
  await editor.open("guitarDuo");
  const before = state();
  const score = before.page.score;
  const bar20 = point((await load()).measures, 20);
  const move = editor.goToMeasure(bar20, score, staff(score, 1));
  await received.promise;
  editor.overview.hide();
  await load();
  release.resolve();
  await expect(move).resolves.toBe(false);
  expect(state().page).toBe(before.page);
  expect(read).toHaveBeenCalledTimes(1);
  expect(submit).not.toHaveBeenCalled();
});

test.each<[string, (data: Overview) => Overview]>([
  ["another session", (data) => ({ ...data, session: "old" })],
  ["another revision", (data) => ({ ...data, revision: "2" })],
  ["wrong score length", (data) => ({ ...data, measureCount: 1 })],
  ["misaligned parts", (data) => ({ ...data, parts: [...data.parts].reverse() })],
  ["missing measures", (data) => ({ ...data, measures: data.measures.slice(1) })],
  [
    "duplicate measure names",
    (data) => ({ ...data, measures: data.measures.map((bar) => ({ ...bar, measure: "m1" })) }),
  ],
  [
    "an identity that disagrees with the page",
    (data) => ({ ...data, measures: data.measures.map((bar, i) => (i ? bar : { ...bar, measure: "other" })) }),
  ],
  [
    "counts that disagree with the page",
    (data) => ({
      ...data,
      parts: data.parts.map((row) => ({ ...row, bars: row.bars.map((bar, i) => (i ? bar : { ...bar, rests: 1 })) })),
    }),
  ],
  [
    "non-integer counts",
    (data) => ({
      ...data,
      parts: data.parts.map((row) => ({ ...row, bars: row.bars.map((bar) => ({ ...bar, pitches: 0.5 })) })),
    }),
  ],
  [
    "negative counts",
    (data) => ({
      ...data,
      parts: data.parts.map((row) => ({ ...row, bars: row.bars.map((bar) => ({ ...bar, percussion: -1 })) })),
    }),
  ],
])("the controller refuses %s", async (_label, alter) => {
  const { model, finish, show, score } = controllerFixture();
  show();
  finish(0, alter);
  await expect.poll(() => model.snapshot()?.status).toBe("error");
  expect(model.snapshot()?.data).toBeNull();
  expect(model.target(score(), "staff0", { number: 17, measure: "m17" })).toBeNull();
});

test("short scores, retired projections and invalid chunks do not request an overview", () => {
  const { model, overview, show, score, replace } = controllerFixture();
  const previous = score();
  replace({ ...previous, measureCount: 16 });
  model.show(previous, 1);
  show();
  replace(previous);
  for (const first of [0, 2, 1.5, 769]) show(first);
  expect(overview).not.toHaveBeenCalled();
});
