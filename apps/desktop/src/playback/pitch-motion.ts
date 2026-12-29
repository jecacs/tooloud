import type { FrettedVibrato } from "@too-loud/notation-adapter";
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
