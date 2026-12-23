/**
 * Measures inside of the window how long a key needs to become visible.
 *
 * These functions run in the page, in Chrome as well as in the native window,
 * so they use nothing from outside of themselves.
 */

declare global {
  interface Window {
    /** Milliseconds from the key to the new drawing, and to the task after its frame. */
    costs: { drawing: number; frame: number }[];
  }
}

/** Starts to watch. The key counts from the moment when the page receives it. */
export function watch(): void {
  window.costs = [];
  let start = 0;
  window.addEventListener("keydown", () => (start = performance.now()), true);
  const sheet = document.querySelector(".drawing");
  if (!sheet) throw new Error("there is no score");
  new MutationObserver(() => {
    const drawing = performance.now() - start;
    // The browser paints after the frame callbacks. The next task comes after that.
    requestAnimationFrame(() => {
      const { port1, port2 } = new MessageChannel();
      port1.onmessage = () => window.costs.push({ drawing, frame: performance.now() - start });
      port2.postMessage(null);
    });
  }).observe(sheet, { childList: true });
}

/** Draws a moving waveform in the corner of the window at every frame, as the meters of a mixer would. */
export function moveMeters(): void {
  const canvas = document.createElement("canvas");
  canvas.width = 400;
  canvas.height = 120;
  canvas.style.cssText = "position:fixed;right:0;bottom:36px";
  document.body.append(canvas);
  const pen = canvas.getContext("2d");
  let frame = 0;
  const draw = () => {
    frame += 1;
    canvas.dataset.frames = String(frame);
    pen?.clearRect(0, 0, 400, 120);
    for (let x = 0; x < 400; x += 1) pen?.fillRect(x, 60, 1, 50 * Math.sin((x + frame) / 9) * Math.sin(frame / 20));
    requestAnimationFrame(draw);
  };
  draw();
}

/** Returns what was measured so far. */
export const costs = (): Window["costs"] => window.costs;

/** The frets to type. One digit enters each of them, and each one changes the note. */
export const FRETS = Array.from({ length: 60 }, (_, index) => String(3 + (index % 7)));

/** Sums up samples as minimum, median, 95th percentile and maximum. */
export function summary(samples: readonly number[]): string {
  const sorted = [...samples].sort((a, b) => a - b);
  const at = (share: number) => (sorted[Math.floor((sorted.length - 1) * share)] ?? Number.NaN).toFixed(1);
  return `min ${at(0)}  median ${at(0.5)}  p95 ${at(0.95)}  max ${at(1)}  (${sorted.length} samples)`;
}
