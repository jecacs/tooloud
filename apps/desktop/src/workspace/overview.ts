import {
  type Instrument,
  isStandardBass,
  type Name,
  type PartView,
  type ScoreWindow,
} from "@too-loud/notation-adapter";
import type { EditorState } from "../editor/editor.ts";
import type { PlaybackState } from "../playback/player.ts";
import type { OverviewBar as ActivityCounts } from "../session/overview.ts";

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

/** The projection identifies bass and electric guitars. Other examples keep their existing labels. */
function instrumentName(instrument: Instrument, score: EditorState["score"], label: "compact" | "full"): string {
  switch (instrument.kind) {
    case "fretted":
      if (instrument.electricGuitar) {
        const count = instrument.strings.length;
        return label === "compact" ? `Electric ${count}` : `Electric guitar, ${count} strings`;
      }
      return score === "guitar" || score === "longGuitar" || score === "guitarDuo" || score === "bass4"
        ? "Guitar"
        : "Fretted instrument";
    case "pitched":
      if (score === "piano") return "Piano";
      if (score === "clarinet") return "Clarinet in B♭";
      return "Pitched instrument";
    case "percussion":
      return score === "percussion" ? "Drums" : "Percussion";
  }
}

export function activeTrack(state: EditorState): { readonly part: PartView; readonly index: number } {
  const { staff, score } = state.page;
  const index = score.parts.findIndex(({ staves }) => staves.some((candidate) => candidate.staff === staff));
  const part = score.parts[index];
  if (!part) throw new Error("The active staff has no track.");
  return { part, index };
}

export function trackName(
  instrument: Instrument,
  state: EditorState,
  index: number,
  label: "compact" | "full" = "compact",
): string {
  const multiple = state.page.score.parts.length > 1;
  if (isStandardBass(instrument)) return multiple ? `Bass ${index + 1}` : "Bass";
  const name =
    multiple && instrument.kind === "fretted" && !instrument.electricGuitar
      ? "Guitar"
      : instrumentName(instrument, state.score, label);
  return multiple ? `${name} ${index + 1}` : name;
}

export function activeTrackName(state: EditorState): string {
  const { part, index } = activeTrack(state);
  return trackName(part.instrument, state, index);
}

/** Playback's written bar, independent of the editing caret and projection. */
export function playingBar({ phase, bar }: PlaybackState): number | null {
  return phase === "playing" ? bar : null;
}

export function describeActivity({ pitches, percussion, rests }: ActivityCounts): string {
  const activity = [];
  if (pitches) activity.push(`${pitches} ${pitches === 1 ? "pitched note" : "pitched notes"}`);
  if (percussion) activity.push(`${percussion} percussion ${percussion === 1 ? "hit" : "hits"}`);
  if (rests) activity.push(`${rests} ${rests === 1 ? "rest" : "rests"}`);
  return activity.join(", ") || "Empty";
}
