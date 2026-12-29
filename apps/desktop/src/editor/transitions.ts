import {
  type BarView,
  type Name,
  type NoteView,
  type ScoreWindow,
  type TransitionKind,
  type TransitionLink,
  validScoreTransitions,
} from "@too-loud/notation-adapter";
import type { Page } from "../session/protocol.ts";

export const TRANSITIONS = {
  shiftSlide: "Shift slide",
  legatoSlide: "Legato slide",
  hammerOn: "Hammer-on",
  pullOff: "Pull-off",
} as const satisfies Record<TransitionKind, string>;

export function validTransitionProjection({ score }: Page): boolean {
  return validScoreTransitions(score);
}

/** Comparison for a validated window. Just the visibility-specific encoding may differ between windows. */
export function comparableTransitionBars(score: ScoreWindow) {
  const pitches = new Map<Name, number>();
  for (const { staves } of score.parts) {
    for (const { bars } of staves) {
      for (const { voices } of bars) {
        for (const { cells } of voices) {
          for (const cell of cells) {
            if (cell.kind !== "notes") continue;
            for (const { note, midi, transitionFrom, transitionTo } of cell.notes) {
              if (midi !== null && (transitionFrom || transitionTo)) pitches.set(note, midi);
            }
          }
        }
      }
    }
  }
  const link = (edge: TransitionLink | undefined, midi: number | null, incoming: boolean) => {
    if (!edge) return;
    const partner = pitches.get(edge.note);
    const ascending =
      edge.ascending ?? (midi !== null && partner !== undefined && (incoming ? partner < midi : midi < partner));
    return { note: edge.note, kind: edge.kind, ascending };
  };
  const tone = ({ transitionFrom, transitionTo, transitionCandidate, ...note }: NoteView) => ({
    ...note,
    transitionFrom: link(transitionFrom, note.midi, true),
    transitionTo: link(transitionTo, note.midi, false),
    transitionCandidate: transitionCandidate && {
      note: transitionCandidate.note,
      ascending: transitionCandidate.ascending,
    },
  });
  return ({ voices, ...bar }: BarView) =>
    JSON.stringify({
      ...bar,
      voices: [...voices]
        .sort((a, b) => a.voice - b.voice)
        .map(({ cells, ...lane }) => ({
          ...lane,
          cells: cells.map((cell) => (cell.kind === "notes" ? { ...cell, notes: cell.notes.map(tone) } : cell)),
        })),
    });
}
