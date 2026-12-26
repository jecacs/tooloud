import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { Page } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const offlineTransport = { url: "/test/chrome/offline-transport.ts", type: "module" };

test.each([44_100, 48_000])("isolates two simultaneous open E attacks at %i Hz", async (rate) => {
  const window = await desk.open();
  try {
    await window.page.addScriptTag(offlineTransport);
    const result = await window.page.evaluate(async (rate) => {
      const endFrame = rate / 4;
      const lead = Math.ceil(0.03 * rate);
      const context = new OfflineAudioContext(2, lead + endFrame, rate);
      const preview = {
        session: "s1",
        revision: "0",
        rate,
        endFrame,
        bars: [{ number: 1, start: 0, end: endFrame }],
        holds: [
          { part: "s1p1", key: 64, velocity: 127, start: 0, end: rate / 10 },
          { part: "s1p2", key: 64, velocity: 80, start: 0, end: rate / 5 },
        ],
      };
      const mix = new Map([
        ["s1p1", { muted: true, solo: false, volume: 100, pan: 0 }],
        ["s1p2", { muted: false, solo: false, volume: 100, pan: 100 }],
      ]);
      const transport = globalThis.window.offlineTransportFor(context, preview, 1, false, 1, mix);
      try {
        transport.update();
        const rendered = await context.startRendering();
        const left = rendered.getChannelData(0);
        const right = rendered.getChannelData(1);
        const peak = (samples: Float32Array) => samples.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
        return {
          finite: left.every(Number.isFinite) && right.every(Number.isFinite),
          left: peak(left),
          rightAttack: peak(right.subarray(lead, lead + Math.round(0.025 * rate))),
          rightRelease: peak(right.subarray(lead + Math.round(0.12 * rate), lead + Math.round(0.17 * rate))),
          before: peak(right.subarray(0, lead)),
          after: peak(right.subarray(lead + Math.round(0.2 * rate))),
        };
      } finally {
        transport.dispose();
      }
    }, rate);
    expect(result.finite).toBe(true);
    expect(result.left).toBe(0);
    expect(result.rightAttack).toBeGreaterThan(0.042);
    expect(result.rightAttack).toBeLessThan(0.055);
    expect(result.rightRelease).toBeGreaterThan(0.014);
    expect(result.before).toBe(0);
    expect(result.after).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([44_100, 48_000])("uses the committed Guitar Duo routes for both attacks at %i Hz", async (rate) => {
  const window = await desk.open();
  try {
    await window.page.addScriptTag(offlineTransport);
    const result = await window.page.evaluate(async (rate) => {
      const headers = { "x-client": crypto.randomUUID() };
      const send = async <T>(body: object): Promise<T> => {
        const response = await fetch("/session", { method: "POST", headers, body: JSON.stringify(body) });
        const answer = (await response.json()) as { ok?: T; error?: { message: string } };
        if (!answer.ok) throw new Error(answer.error?.message ?? "Missing session reply.");
        return answer.ok;
      };
      const opened = await send<Page>({
        call: "open",
        score: "guitarDuo",
        page: {
          first: 1,
          count: 1,
          step: { base: "quarter", dots: 0, tuplet: null },
          staff: null,
          voice: 1,
          caret: null,
        },
      });
      const [first, second] = opened.score.parts;
      const preview = await send<Preview>({
        call: "preview",
        session: opened.score.session,
        revision: opened.score.revision,
        rate,
      });
      const bar = preview.bars[0];
      if (!first || !second || !bar || first.part === second.part)
        throw new Error("Missing distinct Guitar Duo tracks.");
      const lead = Math.ceil(0.03 * rate);
      const holds = preview.holds.filter((hold) => hold.start < bar.end);
      const { session, revision } = preview;
      const plan = { session, revision, rate, endFrame: bar.end, bars: [bar], holds };
      const mix = new Map([
        [first.part, { muted: true, solo: false, volume: 100, pan: 0 }],
        [second.part, { muted: false, solo: false, volume: 100, pan: 100 }],
      ]);
      const render = async (plan: Preview) => {
        const context = new OfflineAudioContext(2, lead + bar.end, rate);
        const transport = globalThis.window.offlineTransportFor(context, plan, 1, false, 1, mix);
        try {
          transport.update();
          const preparingSecondBeat = context.suspend(0.46).then(() => {
            transport.update();
            return context.resume();
          });
          const [rendered] = await Promise.all([context.startRendering(), preparingSecondBeat]);
          return rendered;
        } finally {
          transport.dispose();
        }
      };
      const rendered = await render(plan);
      // Keep the committed route and attack frame in a separate Dead control.
      const withDead = await render({
        ...plan,
        holds: holds.map((hold) => (hold.start === rate / 2 ? { ...hold, dead: true } : hold)),
      });
      const peak = (samples: Float32Array) => samples.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
      const right = rendered.getChannelData(1);
      const deadRight = withDead.getChannelData(1);
      return {
        first: first.part,
        second: second.part,
        holds,
        left: peak(rendered.getChannelData(0)),
        attack: peak(right.subarray(lead, lead + Math.round(0.025 * rate))),
        nextAttack: peak(right.subarray(lead + rate / 2, lead + Math.round(0.525 * rate))),
        deadLeft: peak(withDead.getChannelData(0)),
        deadAttack: peak(deadRight.subarray(lead + rate / 2, lead + Math.round(0.56 * rate))),
        deadTail: peak(deadRight.subarray(lead + Math.round(0.56 * rate))),
      };
    }, rate);
    expect(result.holds).toHaveLength(3);
    expect(result.holds).toEqual(
      expect.arrayContaining([
        { part: result.first, key: 64, velocity: 80, start: 0, end: rate / 2 },
        { part: result.second, key: 64, velocity: 80, start: 0, end: rate / 2 },
        { part: result.second, key: 64, velocity: 80, start: rate / 2, end: rate },
      ]),
    );
    expect(result.left).toBe(0);
    expect(result.attack).toBeGreaterThan(0.042);
    expect(result.attack).toBeLessThan(0.055);
    expect(result.nextAttack).toBeCloseTo(result.attack, 3);
    expect(result.deadLeft).toBe(0);
    expect(result.deadAttack).toBeGreaterThan(0.015);
    expect(result.deadTail).toBe(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test.each([44_100, 48_000])(
  "changes a held voice and the next loop pass then stops mid-note at %i Hz",
  async (rate) => {
    const window = await desk.open();
    try {
      await window.page.addScriptTag(offlineTransport);
      const result = await window.page.evaluate(async (rate) => {
        const frame = (time: number) => Math.round(time * rate);
        const endFrame = frame(0.25);
        const context = new OfflineAudioContext(2, frame(0.5), rate);
        const neutral = { muted: false, solo: false, volume: 100, pan: 0 };
        const preview = {
          session: "s1",
          revision: "4",
          rate,
          endFrame,
          bars: [{ number: 1, start: 0, end: endFrame }],
          holds: [
            { part: "s1p1", key: 64, velocity: 80, start: 0, end: frame(0.2) },
            { part: "s1p2", key: 64, velocity: 80, start: 0, end: frame(0.19) },
          ],
        };
        const transport = globalThis.window.offlineTransportFor(
          context,
          preview,
          1,
          true,
          1,
          new Map([
            ["s1p1", { ...neutral, muted: true }],
            ["s1p2", { ...neutral, pan: 100 }],
          ]),
        );
        const at = (time: number, action: () => void) =>
          context.suspend(time).then(() => {
            action();
            return context.resume();
          });
        const pending = [
          at(0.1, () => {
            transport.setTrackMix(
              new Map([
                ["s1p1", { ...neutral, solo: true, pan: -100 }],
                ["s1p2", { ...neutral, solo: true, muted: true }],
              ]),
            );
          }),
          at(0.155, () => {
            transport.setTrackMix(
              new Map([
                ["s1p1", { ...neutral, solo: true, pan: -100 }],
                ["s1p2", { ...neutral, solo: true, pan: 100 }],
              ]),
            );
          }),
          at(0.17, () => transport.setLevel(0.5)),
          at(0.22, () => {
            transport.update();
          }),
          at(0.24, () => {
            transport.setTrackMix(
              new Map([
                ["s1p1", neutral],
                ["s1p2", { ...neutral, solo: true, volume: 50, pan: 50 }],
              ]),
            );
          }),
          at(0.315, () => transport.setLevel(0)),
          at(0.343, () => transport.setLevel(0.5)),
          at(0.38, () => transport.dispose()),
        ];
        try {
          transport.update();
          const [rendered] = await Promise.all([context.startRendering(), ...pending]);
          const left = rendered.getChannelData(0);
          const right = rendered.getChannelData(1);
          const peak = (samples: Float32Array, start: number, end: number) =>
            samples.subarray(frame(start), frame(end)).reduce((max, value) => Math.max(max, Math.abs(value)), 0);
          return {
            finite: left.every(Number.isFinite) && right.every(Number.isFinite),
            firstLeft: peak(left, 0.036, 0.055),
            firstRight: peak(right, 0.036, 0.055),
            heldLeft: peak(left, 0.13, 0.15),
            heldRight: peak(right, 0.13, 0.15),
            halfMaster: peak(left, 0.195, 0.21),
            secondSoloRight: peak(right, 0.195, 0.2),
            loopLeft: peak(left, 0.286, 0.305),
            loopRight: peak(right, 0.286, 0.305),
            masterMutedLeft: peak(left, 0.333, 0.34),
            masterMutedRight: peak(right, 0.333, 0.34),
            beforeStop: peak(right, 0.364, 0.372),
            stoppedLeft: peak(left, 0.39, 0.47),
            stoppedRight: peak(right, 0.39, 0.47),
          };
        } finally {
          transport.dispose();
        }
      }, rate);
      expect(result.finite).toBe(true);
      expect(result.firstLeft).toBe(0);
      expect(result.firstRight).toBeGreaterThan(0.04);
      expect(result.heldLeft).toBeGreaterThan(0.014);
      expect(result.heldRight).toBe(0);
      expect(result.halfMaster / result.heldLeft).toBeCloseTo(0.5, 2);
      expect(result.secondSoloRight / result.halfMaster).toBeCloseTo(1, 2);
      expect(result.loopRight / result.firstRight).toBeCloseTo(0.25, 2);
      expect(result.loopLeft / result.loopRight).toBeCloseTo(0.5, 3);
      expect(result.masterMutedLeft).toBe(0);
      expect(result.masterMutedRight).toBe(0);
      expect(result.beforeStop).toBeGreaterThan(0.0035);
      expect(result.stoppedLeft).toBe(0);
      expect(result.stoppedRight).toBe(0);
      expect(window.complaints).toEqual([]);
    } finally {
      await window.page.close();
    }
  },
);
