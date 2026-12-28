import type { Preview, PreviewBar, PreviewCall } from "../src/playback/player.ts";

/** Echo the scope for a synthetic score whose frame geometry is already integral. */
export function integralPreview(call: PreviewCall, bars: readonly PreviewBar[], peak: number) {
  const { session, revision, rate, practice } = call;
  const receipt: Preview["practice"] = practice && {
    ...practice,
    mode: "integral",
    first: bars.findIndex(({ number }) => number === practice.startBar),
    last:
      practice.throughBar === null ? bars.length - 1 : bars.findIndex(({ number }) => number === practice.throughBar),
    peak,
  };
  return { session, revision, rate, ...(receipt ? { practice: receipt } : {}) };
}
