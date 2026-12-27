import type { Cell, Name } from "@too-loud/notation-adapter";
import type { BeatEndpoint, CaretStop, Page, PassageRange } from "../session/protocol.ts";

export interface BeatRange {
  readonly kind: "beats";
  readonly session: Name;
  readonly revision: string;
  readonly part: Name;
  readonly staff: Name;
  readonly voice: number;
  readonly anchor: BeatEndpoint;
  readonly focus: BeatEndpoint;
}

export const BEAT_COMMANDS_UNAVAILABLE = "This command is unavailable for selected beats.";
export const MAX_CLIPBOARD_EVENTS = 256;

export const endpointOf = ({ measure, number, onset }: CaretStop, event: Name): BeatEndpoint => ({
  bar: { measure, number },
  onset,
  event,
});

export const beatIndex = (page: Page, { bar, onset, event }: BeatEndpoint): number =>
  page.stops.findIndex(
    (stop) =>
      stop.measure === bar.measure && stop.number === bar.number && stop.onset === onset && stop.event === event,
  );

type WrittenCell = Exclude<Cell, { kind: "space" }>;
interface WrittenBeat {
  readonly stop: CaretStop;
  readonly cell: WrittenCell;
}

function voiceIn(page: Page, stop: CaretStop) {
  const part = page.score.parts.find(({ staves }) => staves.some(({ staff }) => staff === page.staff));
  const staff = part?.staves.find(({ staff }) => staff === page.staff);
  const bar = staff?.bars.find(({ measure }) => measure === stop.measure);
  return bar?.voices.find(({ voice }) => voice === page.voice);
}

/** Match a projected stop to a written event in the active voice. */
export function writtenBeat(page: Page, index: number): WrittenBeat | null {
  const stop = page.stops[index];
  if (!stop?.event || stop.within !== 0) return null;
  const cell = voiceIn(page, stop)?.cells[stop.cell];
  if (
    !cell ||
    cell.kind === "space" ||
    cell.event !== stop.event ||
    cell.onset !== stop.onset ||
    !page.score.measures.some(({ measure, number }) => measure === stop.measure && number === stop.number)
  ) {
    return null;
  }
  return { stop, cell };
}

export function beatRange(page: Page, anchor: number, focus: number): BeatRange | null {
  const part = page.score.parts.find(({ staves }) => staves.some(({ staff }) => staff === page.staff));
  const start = writtenBeat(page, anchor);
  const end = writtenBeat(page, focus);
  if (!part || !start || !end) return null;
  const { staff, voice, score } = page;
  const { session, revision } = score;
  const range = {
    kind: "beats",
    session,
    revision,
    part: part.part,
    staff,
    voice,
    anchor: endpointOf(start.stop, start.cell.event),
    focus: endpointOf(end.stop, end.cell.event),
  } as const;
  return selectedBeats(page, range).length > 0 ? range : null;
}

/** Resolve from the supplied projection, rejecting gaps, unknown endpoints and changed authority. */
export function selectedBeats(page: Page, range: BeatRange, limit = Number.POSITIVE_INFINITY): readonly WrittenBeat[] {
  const { session, revision, parts } = page.score;
  if (
    range.session !== session ||
    range.revision !== revision ||
    range.staff !== page.staff ||
    range.voice !== page.voice ||
    !parts.find(({ part }) => part === range.part)?.staves.some(({ staff }) => staff === range.staff)
  ) {
    return [];
  }
  const anchor = beatIndex(page, range.anchor);
  const focus = beatIndex(page, range.focus);
  if (anchor < 0 || focus < 0) return [];
  const first = Math.min(anchor, focus);
  const last = Math.max(anchor, focus);
  if (last - first + 1 > limit || Math.abs(range.anchor.bar.number - range.focus.bar.number) >= 16) return [];
  const beats: WrittenBeat[] = [];
  for (let i = first; i <= last; i++) {
    const beat = writtenBeat(page, i);
    if (!beat) return [];
    const previous = beats.at(-1)?.stop;
    const { stop } = beat;
    if (previous) {
      const adjacent =
        previous.measure === stop.measure
          ? previous.cell + 1 === stop.cell
          : previous.number + 1 === stop.number &&
            stop.cell === 0 &&
            previous.cell + 1 === voiceIn(page, previous)?.cells.length;
      if (!adjacent) return [];
    }
    beats.push(beat);
  }
  return beats;
}

/** The transport always names the range in written order, independent of its direction. */
export function passageRange(range: BeatRange, beats: readonly WrittenBeat[]): PassageRange | null {
  const first = beats[0];
  const last = beats.at(-1);
  if (!first || !last) return null;
  const { part, staff, voice } = range;
  return {
    part,
    staff,
    voice,
    from: endpointOf(first.stop, first.cell.event),
    to: endpointOf(last.stop, last.cell.event),
  };
}
