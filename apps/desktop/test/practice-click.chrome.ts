import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import type { PreviewClick } from "../src/playback/practice.ts";
import type { TrackMix } from "../src/playback/track-mix.ts";
import { Desk } from "./chrome.ts";

declare global {
  interface Window {
    offlineClickPlayer?: typeof import("../src/playback/player.ts").Player;
  }
}

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

test.each([
  { rate: 44_100, lead: 1_323, step: 706, beats: 4 },
  { rate: 48_000, lead: 1_440, step: 768, beats: 4 },
  { rate: 44_100, lead: 1_323, step: 706, beats: 3 },
  { rate: 48_000, lead: 1_440, step: 768, beats: 3 },
  { rate: 44_100, lead: 1_323, step: 706, beats: 2 },
  { rate: 48_000, lead: 1_440, step: 768, beats: 2 },
])("renders centered $beats/4 clicks, accents and master mute at $rate Hz", async ({ rate, lead, step, beats }) => {
  const { page } = await desk.open();
  try {
    await page.addScriptTag({
      type: "module",
      content: 'import { Player } from "/src/playback/player.ts"; window.offlineClickPlayer = Player;',
    });
    await page.waitForFunction(() => typeof window.offlineClickPlayer === "function");
    const metrics = await page.evaluate(
      async ({ rate, lead, step, beats }) => {
        const Player = window.offlineClickPlayer;
        if (!Player) throw new Error("Missing browser Player.");
        const NativeContext = window.AudioContext;
        const render = async (click: PreviewClick | undefined, mutedTracks: boolean, level: number) => {
          const offline = new OfflineAudioContext(2, 8_192, rate);
          // Keep the Player's graph and audio nodes native. Only output state and clock are controlled.
          class OfflineOutput {
            readonly sampleRate = rate;
            readonly currentTime = 0;
            readonly destination = offline.destination;
            state: AudioContextState = "suspended";
            onstatechange: (() => void) | null = null;
            readonly createGain = offline.createGain.bind(offline);
            readonly createOscillator = offline.createOscillator.bind(offline);
            readonly createChannelMerger = offline.createChannelMerger.bind(offline);
            readonly createBufferSource = offline.createBufferSource.bind(offline);
            readonly createBuffer = offline.createBuffer.bind(offline);

            async resume() {
              this.state = "running";
            }
            async close() {
              this.state = "closed";
            }
          }
          Object.defineProperty(window, "AudioContext", { configurable: true, value: OfflineOutput });
          const bars = [{ number: 1, start: 0, end: beats * step }];
          const prepare = async (call: PreviewCall): Promise<Preview> => ({
            session: call.session,
            revision: call.revision,
            rate: call.rate,
            bars,
            endFrame: beats * step,
            holds: [
              { part: "left", key: 64, velocity: 80, start: 0, end: step },
              { part: "right", key: 64, velocity: 80, start: 0, end: step },
            ],
            ...(call.practice
              ? {
                  practice: {
                    ...call.practice,
                    first: 0,
                    last: 0,
                    peak: 2,
                    mode: "integral",
                    ...(beats === 2
                      ? { beats: [[0, step]], beatCounts: [2] }
                      : beats === 3
                        ? { beats: [[0, step, 2 * step]], beatCounts: [3] }
                        : { beats: [[0, step, 2 * step, 3 * step]] }),
                  },
                }
              : {}),
          });
          let error: string | null = null;
          const player = new Player(prepare, (state) => {
            if (state.phase === "error") error = state.message;
          });
          const mix: TrackMix = new Map([
            ["left", { muted: mutedTracks, solo: true, volume: 100, pan: -100 }],
            ["right", { muted: mutedTracks, solo: false, volume: 100, pan: 100 }],
          ]);
          player.setTrackMix(mix);
          player.setLevel(level);
          try {
            await player.play("offline", "0", 1, false, 100, click);
            if (error) throw new Error(error);
            return await offline.startRendering();
          } finally {
            player.dispose();
            Object.defineProperty(window, "AudioContext", { configurable: true, value: NativeContext });
          }
        };
        const click = await render("both", true, 1);
        const muted = await render("both", false, 0);
        const guitar = await render(undefined, false, 1);
        const left = click.getChannelData(0);
        const right = click.getChannelData(1);
        const energy = (channel: Float32Array, start = 0, end = channel.length) =>
          channel.slice(start, end).reduce((sum, sample) => sum + sample ** 2, 0);
        const sectionEnergy = (i: number) => energy(left, lead + i * step, lead + (i + 1) * step);
        const width = Math.ceil(rate * 0.014);
        return {
          centered: left.every((sample, frame) => sample === right[frame]),
          finite: left.every(Number.isFinite),
          peak: left.reduce((peak, sample) => Math.max(peak, Math.abs(sample)), 0),
          beforeLead: energy(left, 0, lead),
          accent: sectionEnergy(0),
          regular: [1, 2, 3, 4].filter((i) => i !== beats && i < 2 * beats).map(sectionEnergy),
          countTail: energy(left, lead + width, lead + step),
          downbeat: sectionEnergy(beats),
          muted: energy(muted.getChannelData(0)) + energy(muted.getChannelData(1)),
          guitarLeft: energy(guitar.getChannelData(0)),
          guitarRight: energy(guitar.getChannelData(1)),
        };
      },
      { rate, lead, step, beats },
    );
    expect(metrics.finite).toBe(true);
    expect(metrics.centered).toBe(true);
    expect(metrics.peak).toBeGreaterThan(0.01);
    expect(metrics.peak).toBeLessThan(0.07);
    expect(metrics.beforeLead).toBe(0);
    expect(metrics.countTail).toBe(0);
    for (const regular of metrics.regular) {
      expect(regular).toBeGreaterThan(0.001);
      expect(metrics.accent / regular).toBeGreaterThan(2);
      expect(metrics.accent / regular).toBeLessThan(4);
    }
    expect(metrics.downbeat).toBeCloseTo(metrics.accent, 6);
    expect(metrics.muted).toBe(0);
    expect(metrics.guitarLeft).toBeGreaterThan(0.01);
    expect(metrics.guitarRight).toBe(0);
    console.info("Offline practice click", { rate, beats, ...metrics });
  } finally {
    await page.close();
  }
});
