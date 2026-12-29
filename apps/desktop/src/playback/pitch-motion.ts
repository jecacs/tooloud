import { type Bend, type FrettedVibrato, isBend } from "@too-loud/notation-adapter";
import type { PreviewHold } from "./player.ts";

const NOTE_CENTS = [0, 15, 35] as const;
const BAR_CENTS = [0, 25, 55] as const;

function widthCode(width: FrettedVibrato | undefined): 0 | 1 | 2 {
  return width === "wide" ? 2 : width === "slight" ? 1 : 0;
}

export function pitchMotionKey(hold: PreviewHold): number {
  return widthCode(hold.vibrato) * BAR_CENTS.length + widthCode(hold.tremoloBarVibrato);
}

/** Reuse one second of cents at the output rate. Both integer-rate waves loop at phase zero. */
export function preparePitchMotion(
  context: BaseAudioContext,
  holds: readonly PreviewHold[],
  checkOutput?: () => void,
): Map<number, AudioBuffer> | undefined {
  const { sampleRate } = context;
  let buffers: Map<number, AudioBuffer> | undefined;
  for (const hold of holds) {
    const key = pitchMotionKey(hold);
    if (key === 0 || buffers?.has(key)) continue;
    checkOutput?.();
    const buffer = context.createBuffer(1, sampleRate, sampleRate);
    const samples = buffer.getChannelData(0);
    const note = NOTE_CENTS[widthCode(hold.vibrato)];
    const bar = BAR_CENTS[widthCode(hold.tremoloBarVibrato)];
    for (let frame = 0; frame < samples.length; frame += 1) {
      const time = frame / sampleRate;
      samples[frame] =
        (note && note * Math.sin(2 * Math.PI * 5 * time)) + (bar && bar * Math.sin(2 * Math.PI * 4 * time));
    }
    buffers ??= new Map();
    buffers.set(key, buffer);
  }
  if (buffers) checkOutput?.();
  return buffers;
}

function invalidBend(): Error {
  return new Error("MIDI preview returned an invalid bend.");
}

/** Copy a bounded JSON array without reading an inherited index or invoking a getter. */
function arrayValues(value: unknown, min: number, max: number): unknown[] {
  if (
    !Array.isArray(value) ||
    value.length < min ||
    value.length > max ||
    Reflect.ownKeys(value).length !== value.length + 1
  ) {
    throw invalidBend();
  }
  return Array.from({ length: value.length }, (_, index) => {
    const field = Object.getOwnPropertyDescriptor(value, index);
    if (!field || !Object.hasOwn(field, "value")) throw invalidBend();
    return field.value;
  });
}

/** Read the checked wire shape into arrays owned by the transport. */
export function readBend(hold: object): Bend | undefined {
  if (!("bend" in hold)) return undefined;
  const field = Object.getOwnPropertyDescriptor(hold, "bend");
  if (!field || !Object.hasOwn(field, "value")) throw invalidBend();
  const bend = arrayValues(field.value, 2, 4).map((point) => arrayValues(point, 2, 2));
  if (!isBend(bend)) throw invalidBend();
  return bend;
}

function centsAt(bend: Bend, phase: number): number {
  let priorTime = 0;
  let priorHeight = 0;
  for (const [time, height] of bend) {
    if (phase === time) return height * 50;
    if (phase < time) return (priorHeight + ((height - priorHeight) * (phase - priorTime)) / (time - priorTime)) * 50;
    priorTime = time;
    priorHeight = height;
  }
  return priorHeight * 50;
}

/** Bound automation to the audible span while evaluating the original attack's pass-local curve. */
export function automateBend(
  detune: AudioParam,
  bend: Bend,
  rate: number,
  { startFrame, endFrame, age, tail }: { startFrame: number; endFrame: number; age: number; tail: number },
): void {
  const duration = endFrame - startFrame + age + tail;
  const first = (100 * age) / duration;
  const last = (100 * (duration - tail)) / duration;
  detune.setValueAtTime(centsAt(bend, first), startFrame / rate);
  for (const [time, height] of bend) {
    if (time > first && time < last) {
      detune.linearRampToValueAtTime(height * 50, (startFrame + (duration * time) / 100 - age) / rate);
    }
  }
  detune.linearRampToValueAtTime(centsAt(bend, last), endFrame / rate);
}
