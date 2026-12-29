import { type model, NotationElement, platform, type RenderingResources } from "@coderline/alphatab/core";
import type { ScoreWindow } from "./contract.ts";

export interface EndingBar {
  readonly pass: 1 | 2;
  readonly starts: boolean;
  readonly ends: boolean;
}

/** Use alphaTab's written repeat signs without adding any played bars or beats. */
export function writeRepeatSigns(score: ScoreWindow, masterBars: readonly model.MasterBar[]) {
  const endings = new Map<model.MasterBar, EndingBar>();
  const sections = score.repeatSections ?? [];
  let sectionIndex = 0;
  for (const [index, bar] of masterBars.entries()) {
    const section = sections[sectionIndex];
    const number = score.measures[index]?.number;
    if (!section || number === undefined || number < section.start) continue;
    bar.isRepeatStart = number === section.start;
    const end = section.kind === "counted" ? section.end : section.last;
    if (section.kind === "counted") {
      if (number === end) bar.repeatCount = section.times;
    } else if (number >= section.first) {
      const firstPass = number < section.second;
      const lastOfFirst = number === section.second - 1;
      if (lastOfFirst) bar.repeatCount = 2;
      bar.alternateEndings = firstPass ? 1 : 2;
      endings.set(bar, {
        pass: firstPass ? 1 : 2,
        starts: number === (firstPass ? section.first : section.second),
        ends: firstPass ? lastOfFirst : number === end,
      });
    }
    if (number === end) sectionIndex++;
  }
  return endings;
}

/** The native alternate ending effect lives in the pinned renderer's collision band. */
export interface EndingRenderer {
  readonly bar: model.Bar;
  readonly topEffects: {
    readonly bands: readonly {
      readonly info: { readonly effectId: string };
      readonly glyphs: readonly EndingGlyph[];
    }[];
  };
}

interface EndingGlyph {
  readonly x: number;
  readonly y: number;
  _openLine: boolean;
  _closeLine: boolean;
  paint(x: number, y: number, canvas: platform.ICanvas): void;
}

/** Reuse the renderer's collision bands, correcting only the drawn extent and continuation labels. */
export function fitEndings(
  staves: readonly { readonly barRenderers: readonly EndingRenderer[] }[],
  endings: ReadonlyMap<model.MasterBar, EndingBar>,
  resources: RenderingResources,
): void {
  const font = resources.elementFonts.get(NotationElement.EffectAlternateEndings);
  if (!font) return;
  const padding = resources.engravingSettings.alternateEndingsPadding;
  for (const { barRenderers } of staves) {
    for (const [index, renderer] of barRenderers.entries()) {
      const ending = endings.get(renderer.bar.masterBar);
      if (!ending) continue;
      const band = renderer.topEffects.bands.find(({ info }) => info.effectId === "EffectAlternateEndings");
      const glyph = band?.glyphs[0];
      if (!glyph) continue;
      glyph._openLine = ending.starts;
      glyph._closeLine = ending.ends;
      const continued = index === 0 && !ending.starts;
      const paint = glyph.paint.bind(glyph);
      glyph.paint = (x, y, canvas) => {
        const color = canvas.color;
        canvas.color = resources.mainGlyphColor;
        canvas.beginGroup(`tl-ending-${ending.pass}`);
        try {
          paint(x, y, canvas);
          if (continued) {
            const previousFont = canvas.font;
            const previousBaseline = canvas.textBaseline;
            canvas.font = font;
            canvas.textBaseline = platform.TextBaseline.Top;
            canvas.fillText(
              `${ending.pass}. (cont.)`,
              Math.trunc(x) + canvas.lineWidth / 2 + glyph.x + padding,
              Math.trunc(y) + canvas.lineWidth / 2 + glyph.y + padding,
            );
            canvas.font = previousFont;
            canvas.textBaseline = previousBaseline;
          }
        } finally {
          canvas.endGroup();
          canvas.color = color;
        }
      };
    }
  }
}
