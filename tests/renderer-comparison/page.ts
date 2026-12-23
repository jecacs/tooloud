/**
 * The page in which both renderers draw. The script compare.ts opens it once
 * for each renderer and calls these functions.
 */
import type { Box, Layout, Renderer, ScoreWindow } from "@too-loud/notation-adapter";

export type RendererName = "alphaTab" | "verovio";

/** A sign of the music font. Both fonts number their signs by the SMuFL standard. */
export interface Sign {
  readonly code: string;
  readonly x: number;
  readonly y: number;
}

/** What a part of a screenshot shows. */
export interface Ink {
  /** The share of dark pixels in each row of pixels. */
  readonly rows: readonly number[];
  /** The middle of the dark pixels, from the middle of the box, as a share of its size. */
  readonly offset: readonly [number, number];
}

/** Each renderer in a chunk of its own, so that the build shows what it weighs. */
const RENDERERS: Record<RendererName, () => Promise<Renderer>> = {
  async alphaTab() {
    const adapter = await import("../../packages/notation-adapter/src/alphatab.ts");
    await adapter.loadNotationFonts();
    return adapter.createAlphaTabRenderer();
  },
  async verovio() {
    const adapter = await import("./verovio.ts");
    return adapter.createVerovioRenderer();
  },
};

const host = document.querySelector("#host") as HTMLElement;
let renderer: Renderer;

const comparison = {
  /** Loads a renderer. Returns the milliseconds until its first layout was done. */
  async start(name: RendererName, score: ScoreWindow): Promise<number> {
    const begin = performance.now();
    renderer = await RENDERERS[name]();
    await renderer.layout({ score, width: 1200, scale: 1 });
    return performance.now() - begin;
  },

  /**
   * Lays out a score, shows it and returns everything but the picture. For
   * paper the systems flow, so that the browser can break pages between them.
   */
  async show(score: ScoreWindow, width: number, scale: number, paper = false): Promise<Omit<Layout, "pieces"> & Shown> {
    const layout = await renderer.layout({ score, width, scale });
    host.innerHTML = markup(layout, paper);
    return {
      width: layout.width,
      height: layout.height,
      geometry: layout.geometry,
      pieces: layout.pieces.length,
      markup: host.innerHTML.length,
      elements: host.querySelectorAll("*").length,
    };
  },

  /** Lists the signs of the music font on the page, from left to right in each system. */
  signs(): Sign[] {
    const signs: Sign[] = [];
    // alphaTab writes a sign as text in the music font.
    for (const text of host.querySelectorAll("text")) {
      const code = text.textContent?.codePointAt(0)?.toString(16).toUpperCase() ?? "";
      if (!/^E[0-9A-F]{3}$/.test(code)) continue;
      signs.push({ code, ...onPage(text, text.getStartPositionOfChar(0)) });
    }
    // Verovio defines the outline of a sign once and refers to it.
    for (const use of host.querySelectorAll("use")) {
      const code = /^#(E[0-9A-F]{3})-/.exec(use.getAttribute("xlink:href") ?? "")?.[1];
      if (code) signs.push({ code, ...onPage(use, new DOMPoint()) });
    }
    return signs;
  },

  /** Counts alphaTab's credit lines. Each one is part of the outline of the lines above which it stands. */
  credits(): number {
    const curves = (path: Element) => path.getAttribute("d")?.match(/C/g)?.length ?? 0;
    return [...host.querySelectorAll("path")].filter((path) => curves(path) > 100).length;
  },

  /**
   * Times layouts, and what the page needs from a layout to a painted frame.
   *
   * No script can see the paint itself. So the drawing goes into the page at the
   * start of a frame, and a message waits behind the work of that frame: style,
   * layout and paint. What the graphics process does later is not in the number.
   */
  async time(score: ScoreWindow, samples: number): Promise<{ layout: number[]; paint: number[] }> {
    const times = { layout: [] as number[], paint: [] as number[] };
    for (let sample = 0; sample < samples; sample++) {
      const begin = performance.now();
      const layout = await renderer.layout({ score, width: 1200, scale: 1 });
      times.layout.push(performance.now() - begin);

      await new Promise(requestAnimationFrame);
      const frame = performance.now();
      host.innerHTML = markup(layout);
      await new Promise((resolve) => {
        const { port1, port2 } = new MessageChannel();
        port1.onmessage = resolve;
        port2.postMessage(null);
      });
      times.paint.push(performance.now() - frame);
    }
    return times;
  },

  /** Looks at parts of a screenshot of the host. */
  async ink(png: string, ratio: number, boxes: readonly Box[]): Promise<Ink[]> {
    const file = await fetch(`data:image/png;base64,${png}`);
    const bitmap = await createImageBitmap(await file.blob());
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = canvas.getContext("2d") as OffscreenCanvasRenderingContext2D;
    context.drawImage(bitmap, 0, 0);
    return boxes.map((box) => {
      const [x, y] = [Math.round(box.x * ratio), Math.round(box.y * ratio)];
      const [width, height] = [box.width, box.height].map((side) => Math.max(1, Math.round(side * ratio)));
      const { data } = context.getImageData(x, y, width as number, height as number);
      return inkOf(data, width as number, height as number);
    });
  },
};

interface Shown {
  readonly pieces: number;
  readonly markup: number;
  readonly elements: number;
}

export type Comparison = typeof comparison;
Object.assign(window, { comparison });

function markup({ width, height, pieces }: Layout, paper = false): string {
  const systems = pieces.map(({ box, svg }) => {
    const place = paper ? "" : ` style="position:absolute;left:${box.x}px;top:${box.y}px"`;
    return `<div class="system"${place}>${svg}</div>`;
  });
  const size = paper ? "" : `;height:${height}px`;
  return `<div style="position:relative;width:${width}px${size}">${systems.join("")}</div>`;
}

function onPage(element: SVGGraphicsElement, point: DOMPoint): { x: number; y: number } {
  const { x, y } = point.matrixTransform(element.getScreenCTM() ?? undefined);
  return { x: x + window.scrollX, y: y + window.scrollY };
}

function inkOf(data: Uint8ClampedArray, width: number, height: number): Ink {
  const rows: number[] = [];
  let [count, sumX, sumY] = [0, 0, 0];
  for (let y = 0; y < height; y++) {
    let dark = 0;
    for (let x = 0; x < width; x++) {
      const at = (y * width + x) * 4;
      if ((data[at] ?? 0) + (data[at + 1] ?? 0) + (data[at + 2] ?? 0) > 600) continue;
      dark += 1;
      sumX += x + 0.5;
      sumY += y + 0.5;
    }
    count += dark;
    rows.push(dark / width);
  }
  const middle = (sum: number, side: number) => (count ? sum / count / side - 0.5 : Number.NaN);
  return { rows, offset: [middle(sumX, width), middle(sumY, height)] };
}
