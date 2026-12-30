import { LayoutMode, model, NotationElement, type platform, rendering, Settings } from "@coderline/alphatab/core";
import { drawBends } from "./bends.ts";
import type { ConnectionInk } from "./connection-ink.ts";
import { hasValidStandardBassClaim, type Layout, type LayoutRequest, type Renderer } from "./contract.ts";
import { MUSIC_FONT } from "./fonts.ts";
import { readGeometry } from "./geometry.ts";
import { buildDrawing, type Drawing } from "./model.ts";
import { type EndingRenderer, fitEndings } from "./repeat-ink.ts";
import { reserveSignSpacing } from "./spacing.ts";
import { installTechniqueHeads } from "./technique-heads.ts";
import { drawTies } from "./ties.ts";
import { drawTransitions } from "./transitions.ts";
import { type VoiceInk, voiceInkOf } from "./voice-ink.ts";

export { loadNotationFonts } from "./fonts.ts";

/** Draws with alphaTab. The fonts must be ready before the first layout, see `loadNotationFonts`. */
export function createAlphaTabRenderer(): Renderer {
  let disposed = false;
  return {
    async layout(request) {
      if (disposed) throw new Error("The renderer is disposed.");
      return layOut(request);
    },
    dispose() {
      disposed = true;
    },
  };
}

function layOut({ score, width, scale, voiceFocus }: LayoutRequest): Layout {
  if (score.parts.some(({ instrument }) => !hasValidStandardBassClaim(instrument))) {
    throw new Error("The score has an invalid standard bass projection.");
  }
  const settings = createSettings(scale);
  if (score.parts.some(({ instrument }) => instrument.kind === "fretted")) {
    // The usual E3 allowance leaves room above the hit area of string 1.
    const engraving = settings.display.resources.engravingSettings;
    engraving.staffContentPadding += engraving.oneStaffSpace;
  }
  const ink = voiceInkOf(score, voiceFocus);
  const drawing = buildDrawing(score, settings, ink);
  settings.display.barCount = drawing.barCount;

  const renderer = new rendering.ScoreRenderer(settings);
  try {
    renderer.width = width;
    if (!renderer.canvas) throw new Error("alphaTab has no canvas.");
    const resources = settings.display.resources;
    drawing.rows.printOn(renderer.canvas, resources.tablatureFont, scale);
    if (ink) keepStaffDynamics(renderer.canvas, resources.mainGlyphColor, ink);
    const markerFont = resources.elementFonts.get(NotationElement.EffectMarker);
    if (markerFont && drawing.sectionLabels.size) {
      fitLiteralLabels(
        renderer.canvas,
        markerFont,
        resources.mainGlyphColor,
        drawing.sectionLabels,
        scale,
        10 * markerFont.size,
        (width - PADDING) / scale,
      );
    }
    const textFont = resources.elementFonts.get(NotationElement.EffectText);
    if (textFont && drawing.beatLabels.size) {
      // Leave space for the other attacks and bar signs when a side pane narrows the sheet.
      const maxWidth = Math.min(20 * textFont.size, (width - 2 * PADDING) / (3 * scale));
      fitLiteralLabels(renderer.canvas, textFont, resources.mainGlyphColor, drawing.beatLabels, scale, maxWidth);
    }
    const overhang = fitSystems(renderer, drawing, settings);
    reserveSignSpacing(renderer, drawing);
    installTechniqueHeads(renderer, drawing);
    const pieces: Layout["pieces"][number][] = [];
    const systems = new Map<number, number>();
    let size = { width: 0, height: 0 };
    renderer.partialRenderFinished.on((piece) => {
      if (piece.firstMasterBarIndex >= 0) systems.set(piece.firstMasterBarIndex, pieces.length);
      pieces.push({
        box: { x: piece.x, y: piece.y, width: piece.width, height: piece.height },
        svg: withMusicFont(String(piece.renderResult), settings, drawing.beatLabels.size > 0),
      });
    });
    renderer.renderFinished.on((result) => {
      size = { width: result.totalWidth, height: result.totalHeight };
    });
    // Not renderScore, which hides an exception in an event.
    renderer.renderTracks(drawing.score.tracks);
    if (!renderer.boundsLookup) throw new Error("alphaTab reported no geometry.");
    const { geometry, ties, transitions, bends } = readGeometry(drawing, renderer.boundsLookup, settings, pieces);
    const connections: ConnectionInk | undefined = bends.length ? new Map() : undefined;
    if (ties.length) drawTies(ties, score, drawing, systems, pieces, ink, connections);
    if (transitions.length) drawTransitions(transitions, score, systems, pieces, ink, connections);
    if (connections) drawBends(bends, systems, pieces, scale, connections, ink);
    return { width: Math.max(size.width, overhang()), height: size.height, pieces, geometry };
  } finally {
    renderer.destroy();
  }
}

const DYNAMIC_SYMBOLS = new Set([
  model.MusicFontSymbol.DynamicPPP,
  model.MusicFontSymbol.DynamicPP,
  model.MusicFontSymbol.DynamicPiano,
  model.MusicFontSymbol.DynamicMP,
  model.MusicFontSymbol.DynamicMF,
  model.MusicFontSymbol.DynamicForte,
  model.MusicFontSymbol.DynamicFF,
  model.MusicFontSymbol.DynamicFFF,
]);

/** An inactive attack can carry both a staff-wide dynamic and its own technique. */
function keepStaffDynamics(canvas: platform.ICanvas, main: model.Color, { sharedDynamic }: VoiceInk): void {
  const print = canvas.fillMusicFontSymbol.bind(canvas);
  canvas.fillMusicFontSymbol = (...args) => {
    const { color } = canvas;
    if (color !== sharedDynamic || !DYNAMIC_SYMBOLS.has(args[3])) return print(...args);
    canvas.color = main;
    try {
      print(...args);
    } finally {
      canvas.color = color;
    }
  };
}

/** Restore each generated ID's literal label when alphaTab measures or escapes its text. */
function fitLiteralLabels(
  canvas: platform.ICanvas,
  font: model.Font,
  main: model.Color,
  labels: ReadonlyMap<string, string>,
  scale: number,
  maxWidth: number,
  pageRight?: number,
): void {
  const context = globalThis.document?.createElement("canvas").getContext("2d");
  if (context) context.font = font.toCssString(scale);
  const measure = canvas.measureText.bind(canvas);
  const print = canvas.fillText.bind(canvas);

  const widthOf = (text: string): number => {
    const metrics = context?.measureText(text);
    return metrics ? Math.max(metrics.width, metrics.actualBoundingBoxRight) / scale : measure(text).width;
  };
  const fit = (text: string, width: number): string => {
    if (widthOf(text) <= width) return text;
    const ellipsis = "…";
    if (widthOf(ellipsis) > width) return "";
    const letters = [...text];
    do {
      letters.pop();
      text = letters.join("") + ellipsis;
    } while (widthOf(text) > width);
    return text;
  };

  canvas.measureText = (text) => {
    if (canvas.font !== font) return measure(text);
    const label = labels.get(text);
    if (label === undefined && pageRight === undefined) return measure(text);
    const visible = fit(label ?? text, maxWidth);
    const { height } = measure(label ?? text);
    // Give the effect band the width of the ink for collision and attribution placement.
    return { width: widthOf(visible), height };
  };
  canvas.fillText = (text, x, y) => {
    if (canvas.font !== font) return print(text, x, y);
    const label = labels.get(text);
    if (label === undefined && pageRight === undefined) return print(text, x, y);
    const visible = fit(label ?? text, pageRight === undefined ? maxWidth : Math.min(maxWidth, pageRight - x));
    if (label === undefined || !visible) return print(visible, x, y);

    // At this point text is a generated ID. The label stays in escaped SVG text.
    canvas.beginGroup(text);
    const { color } = canvas;
    try {
      canvas.color = main;
      print(visible, x, y);
    } finally {
      canvas.color = color;
      canvas.endGroup();
    }
  };
}

/** What alphaTab knows about the width of a bar, in its own units. Its types leave this out. */
interface BarSpacing {
  /** The clef, the meter and their like. */
  readonly preBeatSize: number;
  /** The least width in which no sign of the music covers its neighbor. */
  readonly minVoiceWidth: number;
  readonly postBeatSize: number;
}

/** A staff or a tab in one line of the page. */
interface StaffLine {
  readonly barRenderers: readonly EngravedBar[];
  /** Puts alphaTab's credit above the end of the last bar, higher than all that is drawn there. */
  _placeAttribution(skyline: unknown): void;
}

/** Collision bounds after a bar has been fitted to its final width. */
interface EngravedBar extends EndingRenderer {
  width: number;
  readonly height: number;
  /** Only the standard notation renderer uses score positions. */
  getScoreY?(steps: number): number;
  registerOverflowRangeTop(left: number, right: number, height: number): void;
  registerOverflowRangeBottom(left: number, right: number, height: number): void;
}

/** One line of the page. */
interface System {
  readonly x: number;
  /** The brace before the first bar. */
  readonly accoladeWidth: number;
  readonly masterBarsRenderers: readonly { readonly layoutingInfo: BarSpacing }[];
  readonly allStaves: readonly StaffLine[];
}

interface PageLayout {
  _scaleToWidth(system: System, width: number): void;
}

/**
 * Lets a bar reach over the edge of the page if its signs would cover each other inside of it.
 *
 * alphaTab gives every system the width of the page, even one bar that needs
 * more, and then warns that fret numbers overlap. Nobody can read or click
 * them. Such a system gets the least width that keeps its signs apart. All
 * other systems and the line breaks stay as they are.
 *
 * Returns a function that tells, after the layout, how far such systems reach
 * in CSS pixels. It is 0 if all of them fit.
 */
function fitSystems(renderer: rendering.ScoreRenderer, drawing: Drawing, settings: Settings): () => number {
  const { scale, resources } = settings.display;
  const { layout } = renderer as unknown as { readonly layout: PageLayout };
  const fit = layout._scaleToWidth;
  let edge = 0;
  layout._scaleToWidth = (system, width) => {
    const bars = system.masterBarsRenderers.map(({ layoutingInfo }) => layoutingInfo);
    const least = bars.reduce(
      (sum, { preBeatSize, minVoiceWidth, postBeatSize }) => sum + preBeatSize + minVoiceWidth + postBeatSize,
      system.accoladeWidth,
    );
    // alphaTab forgives one unit, which nobody can see.
    const fitted = least > width + 1 ? least : width;
    if (fitted > width) {
      edge = Math.max(edge, (system.x + fitted) * scale + PADDING);
      keepCreditOnPage(system, fitted - width);
    }
    fit.call(layout, system, fitted);
    reserveLedgers(system, drawing, resources.engravingSettings.oneStaffSpace);
    if (drawing.endings.size) fitEndings(system.allStaves, drawing.endings, resources);
  };
  return () => edge;
}

/**
 * Reserve hit area as part of the staff's collision surface before alphaTab places its
 * bar numbers, effects and attribution. Extra space stays with the staff that needs it.
 */
function reserveLedgers({ allStaves }: System, { bars }: Drawing, gap: number): void {
  for (const { barRenderers } of allStaves) {
    for (const renderer of barRenderers) {
      const ledger = bars.get(renderer.bar)?.ledger;
      if (!ledger || !renderer.getScoreY) continue;
      const top = renderer.getScoreY(0);
      if (ledger.above) renderer.registerOverflowRangeTop(0, renderer.width, ledger.above * gap - top);
      if (ledger.below) {
        const bottom = renderer.getScoreY((renderer.bar.staff.standardNotationLineCount - 1) * 2);
        renderer.registerOverflowRangeBottom(0, renderer.width, bottom + ledger.below * gap - renderer.height);
      }
    }
  }
}

/**
 * Leaves alphaTab's credit in sight above a system that reaches over the edge of the page.
 *
 * The credit must stay visible. alphaTab puts it at the end of the first
 * system, where nobody would see it without scrolling. So while alphaTab looks
 * for its place, the last bar ends where the page does.
 */
function keepCreditOnPage({ allStaves }: System, overhang: number): void {
  for (const staff of allStaves) {
    const place = staff._placeAttribution;
    staff._placeAttribution = (skyline) => {
      const last = staff.barRenderers.at(-1);
      if (!last) return;
      const { width } = last;
      last.width = width - overhang;
      place.call(staff, skyline);
      last.width = width;
    };
  }
}

/**
 * alphaTab expects the page to style its music glyphs by a class. Here every
 * piece brings its own style, so it looks the same in any page with the font.
 */
function withMusicFont(svg: string, settings: Settings, beatLabels: boolean): string {
  const { musicFontSize } = settings.display.resources.engravingSettings;
  const style = `display:block;overflow:visible;font-family:${MUSIC_FONT};font-size:${musicFontSize}px`;
  const piece = svg.replace('class="at-surface-svg"', `style="${style}"`);
  return beatLabels ? piece.replace(/(<g class="tl-beat-text-\d+")>/g, '$1 style="white-space:pre">') : piece;
}

/** The empty margin of the page in CSS pixels. */
const PADDING = 12;

function createSettings(scale: number): Settings {
  const settings = new Settings();
  settings.core.engine = "svg";
  settings.core.useWorkers = false;
  settings.core.enableLazyLoading = false;
  settings.core.includeNoteBounds = true;
  settings.display.layoutMode = LayoutMode.Page;
  settings.display.scale = scale;
  settings.display.padding = [PADDING, PADDING];
  // A window mostly ends inside of a longer score, so its last system is an
  // ordinary one. Only a few bars stay at their natural width.
  settings.display.lastSystemFillThreshold = 0.5;
  settings.display.resources.barNumberColor = new model.Color(120, 120, 120);
  settings.display.resources.secondaryGlyphColor = settings.display.resources.mainGlyphColor;
  return settings;
}
