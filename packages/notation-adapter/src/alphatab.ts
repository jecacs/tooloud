import { LayoutMode, model, rendering, Settings } from "@coderline/alphatab/core";
import type { Layout, LayoutRequest, Renderer } from "./contract.ts";
import { MUSIC_FONT } from "./fonts.ts";
import { readGeometry } from "./geometry.ts";
import { buildDrawing } from "./model.ts";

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

function layOut({ score, width, scale }: LayoutRequest): Layout {
  const settings = createSettings(scale);
  if (score.parts.some(({ instrument }) => instrument.kind === "fretted")) {
    // Leave room for guitar ledger positions through E3 above the hit area of string 1.
    const engraving = settings.display.resources.engravingSettings;
    engraving.staffContentPadding += engraving.oneStaffSpace;
  }
  const drawing = buildDrawing(score, settings);
  settings.display.barCount = drawing.barCount;

  const renderer = new rendering.ScoreRenderer(settings);
  try {
    renderer.width = width;
    const pieces: Layout["pieces"][number][] = [];
    let size = { width: 0, height: 0 };
    renderer.partialRenderFinished.on((piece) => {
      pieces.push({
        box: { x: piece.x, y: piece.y, width: piece.width, height: piece.height },
        svg: withMusicFont(String(piece.renderResult), settings),
      });
    });
    renderer.renderFinished.on((result) => {
      size = { width: result.totalWidth, height: result.totalHeight };
    });
    // Not renderScore, which hides an exception in an event.
    renderer.renderTracks(drawing.score.tracks);
    if (!renderer.boundsLookup) throw new Error("alphaTab reported no geometry.");
    const geometry = readGeometry(drawing, renderer.boundsLookup, settings, pieces);
    return { ...size, pieces, geometry };
  } finally {
    renderer.destroy();
  }
}

/**
 * alphaTab expects the page to style its music glyphs by a class. Here every
 * piece brings its own style, so it looks the same in any page with the font.
 */
function withMusicFont(svg: string, settings: Settings): string {
  const { musicFontSize } = settings.display.resources.engravingSettings;
  const style = `display:block;overflow:visible;font-family:${MUSIC_FONT};font-size:${musicFontSize}px`;
  return svg.replace('class="at-surface-svg"', `style="${style}"`);
}

function createSettings(scale: number): Settings {
  const settings = new Settings();
  settings.core.engine = "svg";
  settings.core.useWorkers = false;
  settings.core.enableLazyLoading = false;
  settings.core.includeNoteBounds = true;
  settings.display.layoutMode = LayoutMode.Page;
  settings.display.scale = scale;
  settings.display.padding = [12, 12];
  // A window mostly ends inside of a longer score, so its last system is an
  // ordinary one. Only a few bars stay at their natural width.
  settings.display.lastSystemFillThreshold = 0.5;
  settings.display.resources.barNumberColor = new model.Color(120, 120, 120);
  settings.display.resources.secondaryGlyphColor = settings.display.resources.mainGlyphColor;
  return settings;
}
