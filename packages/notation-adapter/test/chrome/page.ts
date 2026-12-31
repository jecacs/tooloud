import type { Layout, ScoreWindow, VoiceFocus } from "../../src/contract.ts";
import { createAlphaTabRenderer, loadNotationFonts, Stage } from "../../src/index.ts";

const host = document.querySelector<HTMLElement>("#host");
if (!host) throw new Error("The page has no host.");
await loadNotationFonts();
const stage = new Stage(host, createAlphaTabRenderer());

/** Shows a score and returns its layout. The tests in the directory above call this. */
async function show(score: ScoreWindow, width: number, scale: number, voiceFocus?: VoiceFocus): Promise<Layout> {
  const shown = await stage.show({ score, width, scale, ...(voiceFocus && { voiceFocus }) });
  if (!shown) throw new Error("The stage refused the score.");
  return shown.layout;
}

/** Noteheads, or the labels that alphaTab centers on a tab line. */
const HEAD = /^[\uE0A2-\uE0AA]$/;
const ACCIDENTAL = /^[\uE260-\uE264]$/;
const isNote = (text: SVGTextElement) =>
  HEAD.test(text.textContent) || (/^(?:\d+|x)$/.test(text.textContent) && text.style.dominantBaseline === "middle");

/** Where the page puts the origin of a text. */
function originOf(text: SVGTextElement): DOMPoint {
  const [x, y] = [text.x.baseVal[0]?.value ?? 0, text.y.baseVal[0]?.value ?? 0];
  return new DOMPoint(x, y).matrixTransform(text.getScreenCTM() ?? undefined);
}

let groups: SVGTextElement[][] = [];

/**
 * Groups heads, fret numbers and optionally visible accidentals. The members lie far
 * apart, so the ink around one of them is its own. Returns the number of groups.
 */
function group(reach: number, accidentals = false): number {
  groups = [];
  for (const text of document.querySelectorAll("text")) {
    if (
      !isNote(text) &&
      !(
        accidentals &&
        ACCIDENTAL.test(text.textContent) &&
        text.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
      )
    )
      continue;
    const { x, y } = originOf(text);
    const isFar = (other: SVGTextElement) => {
      const origin = originOf(other);
      return Math.hypot(origin.x - x, origin.y - y) > 2 * reach;
    };
    const free = groups.find((members) => members.every(isFar));
    if (free) free.push(text);
    else groups.push([text]);
  }
  return groups.length;
}

/** Hides the whole drawing except for one group. */
function reveal(index: number): void {
  for (const svg of document.querySelectorAll("svg")) svg.style.visibility = "hidden";
  for (const text of groups.flat()) text.style.visibility = groups[index]?.includes(text) ? "visible" : "hidden";
}

/** Finds the painted pixels of each member of a group in a screenshot of the page. */
async function ink(index: number, reach: number, png: string, threshold = 127) {
  const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${png}`)).blob());
  const canvas = new OffscreenCanvas(image.width, image.height).getContext("2d");
  if (!canvas) throw new Error("The page has no canvas.");
  canvas.drawImage(image, 0, 0);
  const ratio = devicePixelRatio;
  return (groups[index] ?? []).map((text) => {
    const origin = originOf(text);
    const [left, top] = [Math.round((origin.x - reach) * ratio), Math.round((origin.y - reach) * ratio)];
    const size = Math.round(2 * reach * ratio);
    const { data } = canvas.getImageData(left, top, size, size);
    const [xs, ys]: [number[], number[]] = [[], []];
    let darkest = 255;
    for (let at = 0; at < size * size; at++) {
      const level = data[at * 4] ?? 255;
      if (level > threshold || data[at * 4 + 3] === 0) continue;
      darkest = Math.min(darkest, level);
      xs.push(at % size);
      ys.push(Math.floor(at / size));
    }
    const [x, y] = [Math.min(...xs), Math.min(...ys)];
    const [width, height] = [Math.max(...xs) + 1 - x, Math.max(...ys) + 1 - y];
    return {
      text: text.textContent,
      darkest,
      box: { x: (left + x) / ratio, y: (top + y) / ratio, width: width / ratio, height: height / ratio },
    };
  });
}

const lab = { show, group, reveal, ink, createAlphaTabRenderer };
declare global {
  interface Window {
    lab: typeof lab;
  }
}
window.lab = lab;
