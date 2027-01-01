import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "vitest";
import type { Preview, PreviewCall } from "../src/playback/player.ts";
import { transportFor } from "../src/playback/transport.ts";

class Output {
  readonly destination = {};
  readonly notes: { key: number; start: number; end: number }[] = [];
  readonly clicks: number[] = [];
  currentTime = 0;

  constructor(readonly sampleRate: number) {}

  #frame(seconds: number) {
    return Math.round(seconds * this.sampleRate);
  }

  createChannelMerger() {
    return { connect() {}, disconnect() {} };
  }

  createGain() {
    return {
      ...this.createChannelMerger(),
      gain: {
        value: 0,
        setValueAtTime() {},
        linearRampToValueAtTime() {},
        exponentialRampToValueAtTime() {},
        cancelScheduledValues() {},
      },
    };
  }

  createOscillator() {
    const frequency = { value: 0 };
    const note = { key: 0, start: 0, end: 0 };
    return {
      ...this.createChannelMerger(),
      frequency,
      start: (at: number) => {
        note.key = Math.round(69 + 12 * Math.log2(frequency.value / 440));
        note.start = this.#frame(at);
        this.notes.push(note);
      },
      stop: (at?: number) => {
        if (at !== undefined) note.end = this.#frame(at);
      },
    };
  }

  createBuffer(_channels: number, length: number) {
    const samples = new Float32Array(length);
    return { length, getChannelData: () => samples };
  }

  createBufferSource() {
    return { ...this.createChannelMerger(), start: (at: number) => this.clicks.push(this.#frame(at)), stop() {} };
  }
}

interface Row {
  readonly request: PreviewCall & { readonly call: "preview"; readonly practice: NonNullable<PreviewCall["practice"]> };
  readonly response: { readonly ok: Preview };
}

/** Integrate the authored quarter-note times before rounding any absolute edge. */
function oracle(rate: number, percent: number) {
  const divisor = BigInt(percent) * 137n * 113n * 131n * 120n;
  const quarter = (tempo: bigint) => (6000n * BigInt(rate) * divisor) / (BigInt(percent) * tempo);
  const opening = 3n * quarter(137n);
  const second = quarter(113n);
  const third = second + quarter(131n);
  const offsets = [0n, second, third, third + quarter(120n), third + 2n * quarter(120n)] as const;
  const round = (scaled: bigint) => Number((2n * scaled + divisor) / (2n * divisor));
  const prefix = round(opening);
  const edge = (pass: number, beat: 0 | 1 | 2 | 3 | 4) =>
    round(opening + BigInt(pass) * offsets[4] + offsets[beat]) - prefix;
  return { prefix, edge };
}

const beats = [0, 1, 2, 3] as const;
const keys = [60, 64, 67, 62] as const;
const loop = { throughBar: 2 } as const;

function checkRow({ request, response }: Row, changed = false) {
  const { startBar, click, percent } = request.practice;
  const { rate } = request;
  const { edge, prefix } = oracle(rate, percent);
  const firstBar = 2;
  const lead = Math.ceil(0.03 * rate);
  const count = click === "countIn" || click === "both";
  const metronome = click === "metronome" || click === "both";
  const origin = lead + (count ? edge(0, 4) : 0);
  const out = new Output(rate);
  const transport = transportFor(
    out as unknown as BaseAudioContext,
    response.ok,
    startBar,
    loop,
    1,
    undefined,
    request.practice,
  );
  const update = (frame: number) => {
    out.currentTime = frame / rate;
    return transport.update();
  };
  try {
    const wrap = origin + edge(100, 0);
    const nextCut = origin + edge(100, 1);
    const countBeats = beats.map((beat) => lead + edge(0, beat));
    const checkpoints = new Set([lead, wrap, nextCut - 1, nextCut]);
    const last = origin + edge(101, 0) - 1;
    const stride = Math.floor(rate * 0.075);
    for (let frame = 0; frame < last; frame += stride) checkpoints.add(frame);
    for (const frame of [...checkpoints, last].sort((a, b) => a - b)) {
      const position = update(frame);
      if (frame === lead && count) expect(position).toMatchObject({ countBeat: 1, countTotal: 4, bar: null });
      if (frame === wrap) expect(position).toMatchObject({ bar: firstBar, progress: 0, cursor: { frame: prefix } });
      if (frame === nextCut - 1) {
        expect(position).toMatchObject({
          bar: firstBar,
          performed: { quarterTempo: percent === 70 ? "791/10" : "113" },
        });
      }
      if (frame === nextCut) {
        const art = position?.cursor;
        expect(art?.anchors[1]?.[1]).toBe(art?.frame);
        expect(position).toMatchObject({
          bar: firstBar,
          performed: { quarterTempo: percent === 70 ? "917/10" : "131" },
        });
      }
    }
    const passes = Array.from({ length: 101 }, (_, index) => index);
    const wanted = passes.flatMap((pass) =>
      beats.map((beat) => ({
        key: keys[beat],
        start: origin + edge(pass, beat),
        end: origin + edge(pass, (beat + 1) as 1 | 2 | 3 | 4),
      })),
    );
    const seen = out.notes.filter(({ start }) => start <= last);
    if (changed) {
      const [opening] = wanted;
      if (!opening) throw new Error("Missing the mutated attack's reference interval");
      expect(seen).toHaveLength(wanted.length);
      expect(seen[0]).toEqual({ ...opening, start: opening.start + 1 });
      expect(seen).not.toEqual(wanted);
    } else {
      expect(seen).toEqual(wanted);
    }
    expect(out.clicks.filter((start) => start <= last)).toEqual([
      ...(count ? countBeats : []),
      ...(metronome ? passes.flatMap((pass) => beats.map((beat) => origin + edge(pass, beat))) : []),
    ]);
  } finally {
    transport.dispose();
  }
}

test("schedules exact practice and click frames from freshly emitted Rust replies", () => {
  const scratch = mkdtempSync(join(tmpdir(), "too-loud-practice-wire-"));
  try {
    const primary = join(scratch, "step.json");
    const clicked = join(scratch, "click.json");
    const run = execFileSync(
      "cargo",
      [
        "test",
        "--manifest-path",
        "apps/desktop/session/Cargo.toml",
        "--locked",
        "--offline",
        "--lib",
        "preview::tests::practice_step_wire_fixture",
        "--",
        "--exact",
      ],
      {
        cwd: fileURLToPath(new URL("../../..", import.meta.url)),
        env: { ...process.env, TOO_LOUD_PRACTICE_STEP_DTO: primary, TOO_LOUD_PRACTICE_CLICK_STEP_DTO: clicked },
        encoding: "utf8",
        timeout: 90_000,
      },
    );
    expect(run).toMatch(/1 passed; 0 failed/);
    const plain = JSON.parse(readFileSync(primary, "utf8")) as Row[];
    const clickRows = JSON.parse(readFileSync(clicked, "utf8")) as Row[];
    expect(plain.map(({ request }) => [request.rate, request.practice.percent])).toEqual([
      [44100, 100],
      [44100, 70],
      [48000, 100],
      [48000, 70],
    ]);
    expect(clickRows.map(({ request }) => [request.rate, request.practice.click])).toEqual(
      [44100, 48000].flatMap((rate) => ["countIn", "metronome", "both", undefined].map((click) => [rate, click])),
    );
    for (const row of [...plain, ...clickRows.filter(({ request }) => request.practice.click)]) {
      const { session, revision, rate, practice } = row.request;
      expect(row.response.ok).toMatchObject({ session, revision, rate, practice });
      checkRow(row);
    }

    const [first] = plain;
    const broken = clickRows[1];
    if (!first || !broken) throw new Error("The Rust fixture omitted a required negative control");
    const { holds, ...fields } = first.response.ok;
    const [note, ...rest] = holds;
    if (!note) throw new Error("The Rust fixture omitted its opening attack");
    const shifted = { ...fields, holds: [{ ...note, start: note.start + 1 }, ...rest] };
    checkRow({ ...first, response: { ok: shifted } }, true);
    expect(() =>
      transportFor(
        new Output(broken.request.rate) as unknown as BaseAudioContext,
        { ...broken.response.ok, practice: undefined } as unknown as Preview,
        2,
        loop,
        1,
        undefined,
        broken.request.practice,
      ),
    ).toThrow("MIDI preview returned invalid practice timing.");
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}, 120_000);
