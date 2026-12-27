import { afterEach, expect, test, vi } from "vitest";
import { currentStop, Editor, type EditorState } from "../src/editor/editor.ts";
import { FOLLOW_WAIT_MS } from "../src/editor/follow.ts";
import { revealOffset } from "../src/editor/follow-scroll.ts";
import type { PlaybackState } from "../src/playback/player.ts";
import type { Page, PageRequest, SessionPort } from "../src/session/protocol.ts";
import { type RustPort, startRust } from "./rust.ts";

let rust: RustPort | undefined;
afterEach(() => {
  vi.useRealTimers();
  rust?.end();
  rust = undefined;
});

function fixture(read?: (port: RustPort, ...call: Parameters<SessionPort["read"]>) => Promise<Page>) {
  const port = startRust();
  rust = port;
  const reads: PageRequest[] = [];
  const writes: Parameters<SessionPort["submit"]>[0][] = [];
  const starts: { start: number; mode: boolean | { throughBar: number } }[] = [];
  const owners: ((state: PlaybackState) => void)[] = [];
  const editor = new Editor(
    {
      ...port,
      read(session, request) {
        reads.push(request);
        return read ? read(port, session, request) : port.read(session, request);
      },
      submit(intent, request) {
        writes.push(intent);
        return port.submit(intent, request);
      },
      async preview() {
        throw new Error("This test controls the playback clock.");
      },
    },
    (_preview, changed) => {
      owners.push(changed);
      return {
        async play(_session, _revision, start, mode) {
          starts.push({ start, mode });
        },
        dispose: () => {},
      };
    },
  );
  const playBar = (bar: number, owner = owners.length - 1) =>
    owners[owner]?.({ phase: "playing", bar, progress: 0.25, message: null });
  const state = () => {
    const current = editor.state();
    if (!current) throw new Error("No editing score.");
    return current;
  };
  return { editor, state, playBar, reads, writes, starts };
}

test("playing from written bar 16 reads one page at 17 without changing the editable score", async () => {
  const { editor, state, playBar, reads, writes } = fixture();
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 16 });
  const before = state();
  expect(currentStop(before).number).toBe(16);
  await editor.play();
  playBar(16);
  expect(reads).toEqual([]);
  playBar(17);
  playBar(18);
  expect(reads).toEqual([expect.objectContaining({ first: 17, count: 16, staff: before.page.staff, voice: 1 })]);
  await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
  expect(editor.follow()?.page?.score?.measures.at(-1)?.number).toBe(32);
  expect(state()).toBe(before);
  expect(writes).toEqual([]);
  editor.stopPlayback();
  expect(editor.follow()).toBeNull();
});

test("the duo clamps the final read to bars 5–20 on the selected, silent staff", async () => {
  const { editor, state, playBar, reads, writes } = fixture();
  await editor.open("guitarDuo");
  const second = state().page.score.parts[1]?.staves[0]?.staff;
  if (!second) throw new Error("Missing second guitar.");
  await editor.selectTrack(second, state().page.score);
  await editor.play();
  reads.length = 0;
  const before = state();
  playBar(16);
  playBar(17);
  playBar(20);
  expect(reads).toEqual([expect.objectContaining({ first: 5, count: 16, staff: second, voice: 1 })]);
  await expect.poll(() => editor.follow()?.page?.score?.measures.at(-1)?.number).toBe(20);
  const score = editor.follow()?.page?.score;
  expect(score?.parts).toHaveLength(1);
  expect(score?.parts[0]?.staves[0]).toMatchObject({ staff: second, bars: { length: 16 } });
  expect(score?.measures[0]?.number).toBe(5);
  expect(state()).toBe(before);
  expect(writes).toEqual([]);
  editor.stopPlayback();
});

function holdReads() {
  const replies: { resolve: () => void; reject: () => void }[] = [];
  const read = async (port: RustPort, session: Parameters<SessionPort["read"]>[0], wanted: PageRequest) => {
    const page = port.read(session, wanted);
    await new Promise<void>((resolve, fail) => {
      replies.push({ resolve, reject: () => fail(new Error("Retired page")) });
    });
    return page;
  };
  return { replies, read };
}

test("a held A → B → A and same-revision Stop/replay require a fresh read of A", async () => {
  const { replies, read } = holdReads();
  const { editor, state, playBar, reads, writes, starts } = fixture(read);
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 16 });
  const before = state();
  try {
    await editor.play();
    playBar(17);
    const old = editor.follow()?.page?.id;
    playBar(33);
    playBar(17);
    expect(editor.follow()?.page?.id).toBeGreaterThan(old ?? 0);
    expect(reads.map(({ first }) => first)).toEqual([17]);

    editor.stopPlayback();
    await editor.idle();
    await editor.play();
    playBar(17);
    const fresh = editor.follow()?.page?.id;
    playBar(33, 0);
    expect(editor.follow()?.page?.id).toBe(fresh);
    expect(editor.follow()?.page?.score).toBeNull();

    replies[0]?.resolve();
    await expect.poll(() => reads.map(({ first }) => first)).toEqual([17, 17]);
    expect(editor.follow()?.page?.score).toBeNull();
    replies[1]?.resolve();
    await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
    expect(editor.follow()?.page?.id).toBe(fresh);
    expect(starts).toEqual([
      { start: 16, mode: false },
      { start: 16, mode: false },
    ]);
    expect(state()).toBe(before);
    expect(writes).toEqual([]);
  } finally {
    editor.stopPlayback();
    for (const reply of replies) reply.resolve();
  }
});

test("a reversed, muted 1–17 loop keeps its target while following is paused and resumed", async () => {
  const { editor, state, playBar, reads, writes, starts } = fixture();
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 17 });
  const source = state().page.score;
  const upper = source.measures.find(({ number }) => number === 17);
  const lower = source.measures.find(({ number }) => number === 16);
  if (!upper || !lower) throw new Error("Missing loop endpoints.");
  await editor.selectBars(upper, lower, source);
  await editor.perform({ do: "extendBarsTo", to: "first" });
  // Extending to the first bar brings the edit page to 1–16 and leaves its anchor at 17.
  const range = state().range;
  expect(range).toMatchObject({ kind: "bars", anchor: { number: 17 }, focus: { number: 1 } });
  editor.toggleLoop();
  editor.togglePreviewMute();
  await editor.play();
  expect(editor.playback().loop).toBe(true);
  expect(state().page.score.measures.at(-1)?.number).toBe(16);
  playBar(1);
  playBar(17);
  await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
  playBar(1);
  expect(editor.follow()?.page).toBeNull();
  expect(editor.playback().loopTarget).toMatchObject({ from: { number: 1 }, to: { number: 17 } });
  expect(starts).toEqual([{ start: 1, mode: { throughBar: 17 } }]);
  const count = reads.length;
  editor.setFollowing(false);
  playBar(17);
  playBar(1);
  expect(reads).toHaveLength(count);
  expect(editor.follow()).toMatchObject({ enabled: false, page: null });
  editor.setFollowing(true);
  playBar(17);
  await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
  expect(state().range).toBe(range);
  expect(writes).toEqual([]);
  editor.stopPlayback();
});

test.each([
  ["revision", (page: Page) => ({ ...page, score: { ...page.score, revision: "99" } })],
  ["window", (page: Page) => ({ ...page, score: { ...page.score, measures: page.score.measures.slice(1) } })],
  [
    "overlap",
    (page: Page) => ({
      ...page,
      score: {
        ...page.score,
        measures: page.score.measures.map((head) => (head.number === 5 ? { ...head, measure: "wrong" } : head)),
      },
    }),
  ],
  ["staff", (page: Page) => ({ ...page, staff: "other" })],
  ["voice", (page: Page) => ({ ...page, voice: 2 })],
] as const)("an invalid %s cannot adopt editing state or trigger a retry per tick", async (_kind, change) => {
  let wrong = true;
  const { editor, state, playBar, reads, writes } = fixture(async (port, session, request) => {
    const page = await port.read(session, request);
    return wrong ? change(page) : page;
  });
  await editor.open("guitarDuo");
  const before = state();
  await editor.play();
  playBar(17);
  await expect.poll(() => editor.follow()?.enabled).toBe(false);
  expect(editor.follow()?.message).toContain("no longer matches");
  expect(editor.playback().phase).toBe("playing");
  playBar(18);
  playBar(19);
  expect(reads).toHaveLength(1);
  wrong = false;
  editor.setFollowing(true);
  await expect.poll(() => editor.follow()?.page?.score?.measures.at(-1)?.number).toBe(20);
  expect(reads).toHaveLength(2);
  expect(state()).toBe(before);
  expect(writes).toEqual([]);
  editor.stopPlayback();
});

test("a missing page times out once and a late failure cannot clear the resumed demand", async () => {
  const { replies, read } = holdReads();
  const { editor, state, playBar, reads, writes } = fixture(read);
  await editor.open("longGuitar");
  const original = state();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    await editor.play();
    playBar(17);
    vi.advanceTimersByTime(FOLLOW_WAIT_MS);
    expect(editor.follow()).toMatchObject({ enabled: false, page: null, message: "The playback page did not arrive." });
    expect(editor.playback().phase).toBe("playing");
    expect(reads).toHaveLength(1);
    playBar(18);
    playBar(19);
    expect(reads).toHaveLength(1);
    editor.setFollowing(true);
    const latest = editor.follow()?.page?.id;
    expect(editor.follow()?.page?.score).toBeNull();
    replies[0]?.reject();
    await vi.advanceTimersByTimeAsync(0);
    expect(reads).toHaveLength(2);
    expect(editor.follow()?.page?.id).toBe(latest);
    expect(editor.follow()?.message).toBeNull();
    replies[1]?.resolve();
    vi.useRealTimers();
    await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
    expect(state()).toBe(original);
    expect(writes).toEqual([]);
  } finally {
    editor.stopPlayback();
    for (const reply of replies) reply.resolve();
  }
});

test("replacing the score keeps the new editor in charge of a late playback read", async () => {
  const { replies, read } = holdReads();
  const { editor, state, playBar, reads, writes } = fixture(read);
  await editor.open("longGuitar");
  try {
    await editor.play();
    playBar(17);
    expect(reads).toHaveLength(1);
    await editor.open("guitarDuo");
    const replacement = state();
    expect(replacement.page.score.measureCount).toBe(20);
    expect(editor.follow()).toBeNull();
    replies[0]?.resolve();
    playBar(17, 0);
    await expect.poll(() => editor.playback().phase).toBe("idle");
    expect(editor.follow()).toBeNull();
    expect(state()).toBe(replacement);
    expect(writes).toEqual([]);
  } finally {
    editor.stopPlayback();
    for (const reply of replies) reply.resolve();
  }
});

test("viewport offsets preserve fitting music and track the actual line across dense ink", () => {
  expect(revealOffset(100, 320, 80, 260, 275)).toBe(0);
  expect(revealOffset(100, 320, 0, 260, 110)).toBe(60);
  expect(revealOffset(100, 320, 145, 260, 110)).toBe(-45);
  expect(revealOffset(100, 500, 140, 180, 160)).toBe(0);
  expect(revealOffset(100, 500, 140, 180, 321)).toBe(17);
  expect(revealOffset(100, 500, 157, 180, 321)).toBe(0);
  expect(revealOffset(400, 800, 170, 300)).toBe(230);
});

test("returning to A during one Play cannot install the first A response", async () => {
  const { replies, read } = holdReads();
  const { editor, state, playBar, reads, writes } = fixture(read);
  await editor.open("longGuitar");
  const original = state();
  try {
    await editor.play();
    playBar(17);
    const owner = editor.follow()?.owner;
    const first = editor.follow()?.page?.id;
    playBar(33);
    playBar(17);
    const newest = editor.follow()?.page?.id;
    expect(newest).toBeGreaterThan(first ?? 0);
    expect(editor.follow()?.owner).toBe(owner);
    expect(reads.map(({ first }) => first)).toEqual([17]);

    replies[0]?.resolve();
    await expect.poll(() => reads.map(({ first }) => first)).toEqual([17, 17]);
    expect(editor.follow()?.page).toEqual({ id: newest, score: null });
    replies[1]?.resolve();
    await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
    expect(editor.follow()?.page?.id).toBe(newest);
    expect(editor.follow()?.owner).toBe(owner);
    expect(state()).toBe(original);
    expect(writes).toEqual([]);
  } finally {
    editor.stopPlayback();
    for (const reply of replies) reply.resolve();
  }
});

test.each([true, false])(
  "a pending fret blocks resume before any hidden projection (already typed: %s)",
  async (settled) => {
    const { editor, state, playBar, reads, writes } = fixture();
    await editor.open("longGuitar");
    await editor.perform({ do: "goto", bar: 16 });
    try {
      await editor.play();
      playBar(16);
      editor.setFollowing(false);
      const typing = editor.perform({ do: "digit", digit: 1 });
      if (settled) await typing;
      editor.setFollowing(true);
      playBar(17);
      await typing;
      expect(editor.follow()).toMatchObject({ enabled: false, page: null });
      expect(currentStop(state()).number).toBe(16);
      expect(state().typed).toBe("1");
      expect(state().page.canUndo).toBe(false);
      expect(reads).toEqual([]);
      expect(writes).toEqual([]);

      await editor.perform({ do: "cancel" });
      editor.setFollowing(true);
      await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
      expect(currentStop(state()).number).toBe(16);
      expect(writes).toEqual([]);
    } finally {
      editor.stopPlayback();
    }
  },
);

test("admitting input after Follow is enabled retires an outstanding playback page", async () => {
  const { replies, read } = holdReads();
  const { editor, state, playBar, reads, writes } = fixture(read);
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 16 });
  try {
    await editor.play();
    playBar(17);
    expect(editor.follow()).toMatchObject({ enabled: true, page: { score: null } });
    expect(reads).toHaveLength(1);
    const typing = editor.perform({ do: "digit", digit: 1 });
    expect(editor.follow()).toMatchObject({ enabled: false, page: null });
    await typing;
    expect(state().typed).toBe("1");
    expect(currentStop(state()).number).toBe(16);
    editor.setFollowing(true);
    replies[0]?.resolve();
    expect(editor.follow()).toMatchObject({ enabled: false, page: null });
    expect(reads).toHaveLength(1);
    expect(writes).toEqual([]);

    await editor.perform({ do: "cancel" });
    editor.setFollowing(true);
    await expect.poll(() => reads).toHaveLength(2);
    expect(editor.follow()?.page?.score).toBeNull();
    replies[1]?.resolve();
    await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
    expect(writes).toEqual([]);
  } finally {
    editor.stopPlayback();
    for (const reply of replies) reply.resolve();
  }
});

test.each(["bar button", "map bar", "track", "score ink"] as const)(
  "a %s queued behind a fret checks the pending fret target when it would be committed",
  async (route) => {
    const { editor, state, playBar, reads, writes } = fixture();
    await editor.open("guitarDuo");
    await editor.perform({ do: "goto", bar: 16 });
    const before = state();
    const old = currentStop(before);
    const point = before.page.stops.find(({ number }) => number === 15);
    const other = before.page.score.parts[1]?.staves[0]?.staff;
    if (!point || !other) throw new Error("Missing the alternate bar and guitar.");
    let visible = true;
    const checks: EditorState[] = [];
    const release = editor.bindDraftVisibility((target) => {
      checks.push(target);
      return visible;
    });
    const move = () => {
      switch (route) {
        case "bar button":
          return editor.perform({ do: "bar", by: -1 });
        case "map bar":
          return editor.goToMeasure(point, state().page.score);
        case "track":
          return editor.selectTrack(other, state().page.score);
        case "score ink":
          return editor.perform({
            do: "click",
            click: {
              score: state().page.score,
              view: "tab",
              staff: state().page.staff,
              measure: point.measure,
              onset: point.onset,
              inside: null,
              string: 1,
              place: null,
              note: null,
            },
          });
      }
    };
    try {
      await editor.play();
      playBar(16);
      const typing = editor.perform({ do: "digit", digit: 1 });
      expect(state().typed).toBe("");
      const queued = move();
      // The old ink retires after admission but before the queued gesture enters the draft.
      visible = false;
      await typing;
      await queued;
      expect(checks).toEqual([expect.objectContaining({ typed: "1" })]);
      const pending = state();
      expect(currentStop(pending)).toEqual(old);
      expect(pending.page).toBe(before.page);
      expect(pending.typed).toBe("1");
      expect(pending.page.canUndo).toBe(false);
      expect(reads).toEqual([]);
      expect(writes).toEqual([]);

      editor.stopPlayback();
      await move();
      expect(state()).toBe(pending);
      expect(writes).toEqual([]);

      visible = true;
      await move();
      expect(writes).toHaveLength(1);
      expect(writes[0]?.expected).toBe(before.page.score.revision);
      expect(state().typed).toBe("");
      expect(state().page.canUndo).toBe(true);
      expect(currentStop(state()).number).toBe(route === "track" ? 16 : 15);
      expect(state().page.staff).toBe(route === "track" ? other : before.page.staff);
    } finally {
      editor.stopPlayback();
      release();
    }
  },
);

test("a playback drawing cannot acquire beats or submit an offscreen fret", async () => {
  const { editor, state, playBar, writes, reads } = fixture();
  await editor.open("longGuitar");
  await editor.perform({ do: "goto", bar: 16 });
  await editor.play();
  playBar(17);
  await expect.poll(() => editor.follow()?.page?.score?.measures[0]?.number).toBe(17);
  const draftVisibility = editor.bindDraftVisibility(() => false);
  try {
    const before = state();
    await editor.perform({ do: "extendBeats", by: 1 }, before.page.score);
    expect(state().range ?? null).toBeNull();
    expect(state().page).toBe(before.page);
    expect(state().barNotice).toBe("Return to editing to select beats.");
    expect(reads).toHaveLength(1);
    expect(writes).toEqual([]);

    editor.setFollowing(false);
    await editor.perform({ do: "digit", digit: 1 }, before.page.score);
    expect(state().typed).toBe("1");
    await editor.perform({ do: "extendBeats", by: 1 }, before.page.score);
    await editor.perform({ do: "confirm" }, before.page.score);
    expect(state().typed).toBe("1");
    expect(state().range ?? null).toBeNull();
    expect(writes).toEqual([]);
    editor.stopPlayback();
    expect(editor.playback().phase).toBe("idle");
  } finally {
    draftVisibility();
  }
});

test("selecting a written beat during preview leaves the captured loop target and Stop available", async () => {
  const { editor, state, playBar, starts, writes } = fixture();
  await editor.open("longGuitar");
  editor.toggleLoop();
  await editor.play();
  playBar(1);
  const target = editor.playback().loopTarget;
  expect(target?.from.number).toBe(1);
  await editor.perform({ do: "extendBeats", by: 1 }, state().page.score);
  expect(state().range?.kind).toBe("beats");
  expect(editor.playback().loopTarget).toBe(target);
  await editor.play();
  expect(starts).toHaveLength(1);
  expect(editor.playback().phase).toBe("playing");
  editor.togglePlayback();
  expect(editor.playback().phase).toBe("idle");
  expect(writes).toEqual([]);
});
