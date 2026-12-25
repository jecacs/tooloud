import type { Instrument, Name, ScoreWindow } from "@too-loud/notation-adapter";
import type { EditorState } from "../editor/editor.ts";
import type { PlaybackState } from "../playback/player.ts";

interface Activity {
  pitches: number;
  percussion: number;
  rests: number;
}

export interface OverviewBar extends Activity {
  readonly number: number;
  readonly measure: Name;
}

interface OverviewTrack {
  readonly part: Name;
  readonly instrument: Instrument;
  readonly staves: readonly Name[];
  readonly bars: readonly OverviewBar[];
}

/** One row per part, with a column for each projected measure in written order. */
export function barOverview({ parts, measures }: ScoreWindow): readonly OverviewTrack[] {
  return parts.map(({ part, instrument, staves }) => {
    const bars = measures.map(({ number, measure }) => ({ number, measure, pitches: 0, percussion: 0, rests: 0 }));
    const byMeasure = new Map(bars.map((bar) => [bar.measure, bar]));
    for (const staff of staves) {
      for (const bar of staff.bars) {
        const activity = byMeasure.get(bar.measure);
        if (!activity) continue;
        for (const voice of bar.voices) {
          for (const cell of voice.cells) {
            if (cell.kind === "rest") activity.rests += 1;
            if (cell.kind !== "notes") continue;
            for (const note of cell.notes) {
              if (note.percussion !== null) activity.percussion += 1;
              if (note.written !== null) activity.pitches += 1;
            }
          }
        }
      }
    }
    return { part, instrument, staves: staves.map(({ staff }) => staff), bars };
  });
}

/** Only the supplied examples carry a known instrument identity in this window. */
export function instrumentName(instrument: Instrument, score: EditorState["score"]): string {
  switch (instrument.kind) {
    case "fretted":
      return score === "guitar" || score === "longGuitar" ? "Guitar" : "Fretted instrument";
    case "pitched":
      if (score === "piano") return "Piano";
      if (score === "clarinet") return "Clarinet in B♭";
      return "Pitched instrument";
    case "percussion":
      return score === "percussion" ? "Drums" : "Percussion";
  }
}

/** Playback's written bar, independent of the editing caret and projection. */
export function playingBar({ phase, bar }: PlaybackState): number | null {
  return phase === "playing" ? bar : null;
}
