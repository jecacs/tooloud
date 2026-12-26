import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewHold } from "../src/playback/player.ts";
import type { Page } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test.each([
  { rate: 44_100, holdFrames: 2756, strokeFrames: 2646 },
  { rate: 48_000, holdFrames: 3000, strokeFrames: 2880 },
])(
  "renders a bounded Dead stroke around the opening Guitar Duo unison at $rate Hz",
  async ({ rate, holdFrames, strokeFrames }) => {
    const window = await desk.open();
    try {
      await window.page.addScriptTag({ url: "/test/chrome/offline-transport.ts", type: "module" });
      const result = await window.page.evaluate(
        async ({ rate, holdFrames, strokeFrames }) => {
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
          const preview = await send<Preview>({
            call: "preview",
            session: opened.score.session,
            revision: opened.score.revision,
            rate,
          });
          const bar = preview.bars[0];
          const opening = preview.holds.filter((hold) => hold.start === 0);
          const [ringing, attack] = opening;
          if (!bar || opening.length !== 2 || !ringing || !attack || ringing.key !== attack.key) {
            throw new Error("Missing the original opening Guitar Duo unison.");
          }
          // Keep only the opening exercise tones. Change one output hold to Dead
          // so this audio test can run independently of the editing controls.
          const dead: PreviewHold = { ...attack, dead: true, end: holdFrames };
          const lead = Math.ceil(0.03 * rate);
          const length = lead + bar.end;
          const render = async (holds: readonly PreviewHold[], level: number) => {
            const context = new OfflineAudioContext(1, length, rate);
            const transport = globalThis.window.offlineTransportFor(
              context,
              { session: preview.session, revision: preview.revision, rate, endFrame: bar.end, bars: [bar], holds },
              1,
              false,
              level,
            );
            try {
              transport.update();
              return (await context.startRendering()).getChannelData(0);
            } finally {
              transport.dispose();
            }
          };
          const controlLevel = 1 / Math.sqrt(2);
          const clip = Math.floor(rate / 50);
          const mixed = await render([ringing, dead], 1);
          const pitched = await render([ringing], controlLevel);
          const noise = await render([dead], controlLevel);
          const repeated = await render([dead], controlLevel);
          const clipped = await render([{ ...dead, end: clip }], controlLevel);
          const peak = (samples: Float32Array) => samples.reduce((max, value) => Math.max(max, Math.abs(value)), 0);
          const quiet = (samples: Float32Array) => peak(samples) < 1e-6;
          return {
            key: ringing.key,
            frameCount: mixed.length,
            finite: [mixed, pitched, noise, repeated, clipped].every((samples) => samples.every(Number.isFinite)),
            quietBefore: quiet(mixed.subarray(0, lead)),
            quietAfterStroke: quiet(noise.subarray(lead + strokeFrames)),
            quietAfterHold: quiet(mixed.subarray(lead + ringing.end)),
            quietAfterClip: quiet(clipped.subarray(lead + clip)),
            deterministic: noise.every((value, frame) => value === repeated[frame]),
            peakNoise: peak(noise.subarray(lead, lead + strokeFrames)),
            peakClipped: peak(clipped.subarray(lead, lead + clip)),
            peakRinging: peak(mixed.subarray(lead + strokeFrames, lead + ringing.end)),
            sumError: mixed.reduce(
              (max, value, frame) => Math.max(max, Math.abs(value - Number(pitched[frame]) - Number(noise[frame]))),
              0,
            ),
          };
        },
        { rate, holdFrames, strokeFrames },
      );
      expect(result).toMatchObject({
        key: 64,
        frameCount: Math.ceil(0.03 * rate) + 2 * rate,
        finite: true,
        quietBefore: true,
        quietAfterStroke: true,
        quietAfterHold: true,
        quietAfterClip: true,
        deterministic: true,
      });
      expect(result.peakNoise).toBeGreaterThan(0.01);
      expect(result.peakClipped).toBeGreaterThan(0.01);
      expect(result.peakRinging).toBeGreaterThan(0.02);
      expect(result.sumError).toBeLessThan(1e-6);
      expect(window.complaints).toEqual([]);
    } finally {
      await window.page.close();
    }
  },
);
