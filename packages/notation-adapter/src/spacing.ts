import { type model, NotationElement, type rendering } from "@coderline/alphatab/core";
import type { Drawing } from "./model.ts";

export const BEND_COLUMN = 52;
const BEAT_LABEL_GAP = 4;

/** The pinned alphaTab page layout measures shared staff/TAB beat springs before wrapping. */
interface PageLayout {
  createEmptyStaffSystem(index: number): {
    measureBars(
      tracks: readonly model.Track[],
      barIndex: number,
      multiRestBars: readonly number[] | null,
    ): {
      readonly layoutingInfo: {
        readonly springs: ReadonlyMap<number, { postSpringWidth: number }>;
        finish(): void;
      };
    };
  };
}

/** Keep authored signs clear when alphaTab justifies the measured bars. */
export function reserveSignSpacing(renderer: rendering.ScoreRenderer, drawing: Drawing): void {
  const bends = bendColumns(drawing);
  const counts = countWidths(renderer, drawing.score.masterBars);
  const labels = beatLabelWidths(renderer, drawing);
  if (bends.size === 0 && counts.size === 0 && labels.size === 0) return;

  const { layout } = renderer as unknown as { readonly layout: PageLayout };
  const create = layout.createEmptyStaffSystem;
  layout.createEmptyStaffSystem = (index) => {
    const system = create.call(layout, index);
    const measure = system.measureBars;
    system.measureBars = (...args) => {
      const measured = measure.apply(system, args);
      const bar = args[1];
      const onsets = bends.get(bar);
      const countRoom = counts.get(bar);
      const labelRoom = labels.get(bar);
      if (!onsets && countRoom === undefined && !labelRoom) return measured;
      const info = measured.layoutingInfo;
      for (const [onset, count] of onsets ?? []) {
        const spring = info.springs.get(onset);
        if (spring) spring.postSpringWidth += count * BEND_COLUMN;
      }
      for (const [onset, width] of labelRoom ?? []) {
        const spring = info.springs.get(onset);
        if (spring) spring.postSpringWidth = Math.max(spring.postSpringWidth, width);
      }
      if (countRoom !== undefined) {
        let last = -Infinity;
        for (const onset of info.springs.keys()) last = Math.max(last, onset);
        const spring = info.springs.get(last);
        if (spring) spring.postSpringWidth += countRoom;
      }
      info.finish();
      return measured;
    };
    return system;
  };
}

function beatLabelWidths(
  { canvas, settings }: rendering.ScoreRenderer,
  { bars, beatLabels }: Drawing,
): ReadonlyMap<number, ReadonlyMap<number, number>> {
  const byBar = new Map<number, Map<number, number>>();
  const font = settings.display.resources.elementFonts.get(NotationElement.EffectText);
  if (!beatLabels.size || !canvas || !font || !settings.notation.isNotationElementVisible(NotationElement.EffectText))
    return byBar;
  const previous = canvas.font;
  canvas.font = font;
  try {
    for (const [bar, { beats }] of bars) {
      for (const voice of beats) {
        for (const beat of voice) {
          const { text } = beat;
          if (!text || !beatLabels.has(text)) continue;
          // AlphaTab's overlay rods constrain natural spacing. The minimum spring width
          // also needs the fitted ink so final justification can't squeeze two labels together.
          const width = Math.ceil(canvas.measureText(text).width) + BEAT_LABEL_GAP;
          const columns = byBar.get(bar.index) ?? new Map<number, number>();
          const onset = beat.absoluteDisplayStart;
          columns.set(onset, Math.max(columns.get(onset) ?? 0, width));
          byBar.set(bar.index, columns);
        }
      }
    }
  } finally {
    canvas.font = previous;
  }
  return byBar;
}

function bendColumns({ notes }: Drawing): ReadonlyMap<number, ReadonlyMap<number, number>> {
  const byBar = new Map<number, Map<number, number>>();
  const byStaff = new Map<string, number>();
  for (const [tone, { view }] of notes) {
    if (!view.bend) continue;
    const { beat } = tone;
    const bar = beat.voice.bar;
    const index = bar.index;
    const onset = beat.absoluteDisplayStart;
    const key = `${bar.id}:${onset}`;
    const count = (byStaff.get(key) ?? 0) + 1;
    byStaff.set(key, count);
    const onsets = byBar.get(index) ?? new Map<number, number>();
    onsets.set(onset, Math.max(count, onsets.get(onset) ?? 0));
    byBar.set(index, onsets);
  }
  return byBar;
}

function countWidths(
  { canvas, settings }: rendering.ScoreRenderer,
  bars: readonly model.MasterBar[],
): ReadonlyMap<number, number> {
  const counts = new Map<number, number>();
  const font = settings.display.resources.elementFonts.get(NotationElement.RepeatCount);
  if (!canvas || !font || !settings.notation.isNotationElementVisible(NotationElement.RepeatCount)) return counts;
  const previous = canvas.font;
  canvas.font = font;
  try {
    for (const bar of bars) {
      if (bar.repeatCount <= 2) continue;
      const { width } = canvas.measureText(`x${bar.repeatCount}`);
      // The pinned count glyph offsets its right edge by another two-thirds of its text width.
      counts.set(bar.index, Math.ceil((width * 5) / 3) + 3);
    }
  } finally {
    canvas.font = previous;
  }
  return counts;
}
