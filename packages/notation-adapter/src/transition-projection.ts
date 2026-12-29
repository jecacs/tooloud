import {
  type Cell,
  type Instrument,
  isTransitionKind,
  type Name,
  type NoteView,
  type ScoreWindow,
  type TransitionCandidate,
  type TransitionKind,
  type TransitionLink,
} from "./contract.ts";
import { playableStop } from "./fretted-projection.ts";
import { validRepeatProjection } from "./repeat-projection.ts";
import {
  checkedWrittenEnd,
  compare,
  EXACT_ONSET,
  exactPositiveLength,
  type Fraction,
  fraction,
} from "./written-time.ts";

type Attack = Extract<Cell, { kind: "notes" }>;
type Fretted = Extract<Instrument, { kind: "fretted" }>;

function pairObject(value: unknown): value is { readonly note: Name } {
  return (
    !!value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    "note" in value &&
    typeof value.note === "string" &&
    value.note.length > 0
  );
}

function validLink(value: unknown): value is TransitionLink {
  return (
    pairObject(value) &&
    "kind" in value &&
    isTransitionKind(value.kind) &&
    (Object.hasOwn(value, "ascending")
      ? Object.keys(value).length === 3 && "ascending" in value && typeof value.ascending === "boolean"
      : Object.keys(value).length === 2)
  );
}

function validCandidate(value: unknown): value is TransitionCandidate {
  return (
    pairObject(value) &&
    "ascending" in value &&
    typeof value.ascending === "boolean" &&
    (Object.hasOwn(value, "clipped")
      ? Object.keys(value).length === 3 && "clipped" in value && value.clipped === true
      : Object.keys(value).length === 2)
  );
}

function marked(note: NoteView): boolean {
  return (
    Object.hasOwn(note, "transitionTo") ||
    Object.hasOwn(note, "transitionFrom") ||
    Object.hasOwn(note, "transitionCandidate")
  );
}

function tone(note: NoteView, cell: Attack, instrument: Fretted) {
  const stop = playableStop(note, instrument);
  if (
    !stop ||
    note.tieFrom ||
    note.tieTo ||
    note.tieEndpoint ||
    note.palmMute ||
    note.letRing ||
    note.articulation ||
    note.vibrato ||
    Object.hasOwn(note, "bend") ||
    cell.tremoloBarVibrato ||
    cell.notes.some((other) => other !== note && other.stop?.string === stop.string)
  )
    return;
  return stop;
}

interface Place {
  readonly cell: Cell | undefined;
  /** Present on the source side when crossing the barline. */
  readonly boundary?: Fraction | undefined;
  readonly crosses?: true;
  readonly repeatSeam?: boolean;
}

function direction(
  from: Place,
  source: Name,
  to: Cell | undefined,
  destination: Name,
  instrument: Fretted,
): boolean | undefined {
  const home = from.cell;
  if (home?.kind !== "notes" || to?.kind !== "notes" || home.event === to.event || source === destination) return;
  const end = checkedWrittenEnd(home.onset, home.value);
  if (!end || typeof to.onset !== "string" || !EXACT_ONSET.test(to.onset)) return;
  if (
    from.crosses
      ? !from.boundary || to.onset !== "0" || compare(end, from.boundary) !== 0n
      : compare(end, fraction(to.onset)) !== 0n
  )
    return;
  const left = home.notes.find(({ note }) => note === source);
  const right = to.notes.find(({ note }) => note === destination);
  const a = left && tone(left, home, instrument);
  const b = right && tone(right, to, instrument);
  if (!a || !b || a.string !== b.string || a.midi === b.midi) return;
  return a.midi < b.midi;
}

function allows(kind: TransitionKind, ascending: boolean): boolean {
  return kind === "hammerOn" ? ascending : kind === "pullOff" ? !ascending : true;
}

/** The visible stop must have at least one playable fret in the hidden partner's direction. */
function roomForPartner({ stop, midi }: NoteView, instrument: Fretted, higher: boolean): boolean {
  return (
    !!stop &&
    midi !== null &&
    (higher ? stop.fret + instrument.capo < instrument.highestFret && midi < 127 : stop.fret > 0)
  );
}

interface Neighbors {
  readonly previous: Place;
  readonly next: Place;
  readonly clippedIncoming: boolean;
  readonly clippedOutgoing: boolean;
}

/** Visible pairs must be reciprocal. A clipped name belongs to one directed edge at a real window boundary. */
export function validScoreTransitions(score: ScoreWindow): boolean {
  const { measures, measureCount, parts } = score;
  const first = measures[0]?.number;
  if (
    !Number.isSafeInteger(measureCount) ||
    first === undefined ||
    !Number.isSafeInteger(first) ||
    first < 1 ||
    first + measures.length - 1 > measureCount
  )
    return false;
  const lengths = new Map<number, Fraction>();
  for (const [index, head] of measures.entries()) {
    if (head?.number !== first + index) return false;
    if (Object.hasOwn(head, "actualLength")) {
      const length = exactPositiveLength(head.actualLength);
      if (!length) return false;
      lengths.set(index, length);
    }
  }

  // The host can issue repeat-safe transitions even when tie editing stays disabled.
  const permitsTransitions =
    score.nonlinearForm === "repeat"
      ? score.tieEditingUnavailable === true && validRepeatProjection(score)
      : score.nonlinearForm === undefined && !score.tieEditingUnavailable;
  const repeatSeams = new Set<number>();
  if (permitsTransitions && score.nonlinearForm === "repeat") {
    // Store the destination of each unsafe written crossing proved by this window.
    for (const section of score.repeatSections ?? []) {
      repeatSeams.add(section.start);
      if (section.kind === "alternate") {
        repeatSeams.add(section.first);
        repeatSeams.add(section.second);
      } else if (section.end < measureCount) {
        repeatSeams.add(section.end + 1);
      }
    }
  }

  const visible = new Set<Name>();
  const hidden = new Set<Name>();
  const claim = (name: Name) => {
    if (hidden.has(name)) return false;
    hidden.add(name);
    return true;
  };

  for (const { instrument, staves } of parts) {
    for (const { bars } of staves) {
      if (bars.length !== measures.length) return false;
      for (const [bar, home] of bars.entries()) {
        if (home.measure !== measures[bar]?.measure) return false;
        const incomingRepeatSeam = repeatSeams.has(first + bar);
        const outgoingRepeatSeam = repeatSeams.has(first + bar + 1);
        const voices = new Set<number>();
        for (const { voice, cells } of home.voices) {
          if (voices.has(voice)) return false;
          voices.add(voice);
          for (const [index, cell] of cells.entries()) {
            if (cell.kind !== "notes") continue;
            for (const note of cell.notes) {
              if (typeof note?.note !== "string" || !note.note || visible.has(note.note)) return false;
              visible.add(note.note);
              if (!marked(note)) continue;
              if (!permitsTransitions || instrument.kind !== "fretted" || !tone(note, cell, instrument)) return false;

              const atStart = index === 0;
              const atEnd = index === cells.length - 1;
              const length = lengths.get(bar);
              const end = atEnd && length ? checkedWrittenEnd(cell.onset, cell.value) : undefined;
              const previous: Place = atStart
                ? {
                    cell: bars[bar - 1]?.voices.find((lane) => lane.voice === voice)?.cells.at(-1),
                    boundary: lengths.get(bar - 1),
                    crosses: true,
                    repeatSeam: incomingRepeatSeam,
                  }
                : { cell: cells[index - 1] };
              const next: Place = atEnd
                ? {
                    cell: bars[bar + 1]?.voices.find((lane) => lane.voice === voice)?.cells[0],
                    boundary: length,
                    crosses: true,
                    repeatSeam: outgoingRepeatSeam,
                  }
                : { cell: cells[index + 1] };
              const context = {
                previous,
                next,
                clippedIncoming: bar === 0 && first > 1 && atStart && cell.onset === "0",
                clippedOutgoing:
                  bar === measures.length - 1 &&
                  first + bar < measureCount &&
                  !!length &&
                  !!end &&
                  compare(end, length) === 0n,
              };
              if (!validEdge(note, cell, context, instrument, claim)) return false;
            }
          }
        }
      }
    }
  }
  return [...hidden].every((note) => !visible.has(note));
}

function validEdge(
  note: NoteView,
  home: Attack,
  { previous, next, clippedIncoming, clippedOutgoing }: Neighbors,
  instrument: Fretted,
  claim: (name: Name) => boolean,
): boolean {
  const { transitionFrom: incoming, transitionTo: outgoing, transitionCandidate: candidate } = note;
  if (Object.hasOwn(note, "transitionFrom")) {
    if (previous.repeatSeam || !validLink(incoming)) return false;
    if (incoming.ascending !== undefined) {
      if (
        !clippedIncoming ||
        !roomForPartner(note, instrument, !incoming.ascending) ||
        !allows(incoming.kind, incoming.ascending) ||
        !claim(incoming.note)
      )
        return false;
    } else {
      const from = previous.cell?.kind === "notes" && previous.cell.notes.find(({ note }) => note === incoming.note);
      const link = from ? from.transitionTo : undefined;
      const ascending = direction(previous, incoming.note, home, note.note, instrument);
      if (
        !validLink(link) ||
        link.note !== note.note ||
        link.kind !== incoming.kind ||
        link.ascending !== undefined ||
        ascending === undefined ||
        !allows(incoming.kind, ascending)
      )
        return false;
    }
  }

  if (Object.hasOwn(note, "transitionTo") && !validLink(outgoing)) return false;
  if (Object.hasOwn(note, "transitionCandidate") && !validCandidate(candidate)) return false;
  if (!outgoing && !candidate) return true;
  const partner = outgoing?.note ?? candidate?.note;
  if (next.repeatSeam || !partner) return false;
  if (outgoing && candidate && outgoing.note !== candidate.note) return false;
  const clip = outgoing ? outgoing.ascending !== undefined : candidate?.clipped === true;
  if (candidate && (candidate.clipped === true) !== clip) return false;
  if (clip) {
    const ascending = outgoing?.ascending ?? candidate?.ascending;
    return (
      clippedOutgoing &&
      ascending !== undefined &&
      roomForPartner(note, instrument, ascending) &&
      (!candidate || candidate.ascending === ascending) &&
      (!outgoing || allows(outgoing.kind, ascending)) &&
      claim(partner)
    );
  }

  const destination = next.cell?.kind === "notes" && next.cell.notes.find(({ note }) => note === partner);
  const link = destination ? destination.transitionFrom : undefined;
  const ascending = direction({ ...next, cell: home }, note.note, next.cell, partner, instrument);
  return (
    ascending !== undefined &&
    (!outgoing ||
      (validLink(link) &&
        link.note === note.note &&
        link.kind === outgoing.kind &&
        link.ascending === undefined &&
        allows(outgoing.kind, ascending))) &&
    (!candidate || (candidate.ascending === ascending && (!link || link.note === note.note)))
  );
}
