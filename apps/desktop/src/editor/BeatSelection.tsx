import type { Box, Geometry, Name, NoteBox, View } from "@too-loud/notation-adapter";
import { Fragment, type RefObject } from "react";
import type { Page } from "../session/protocol.ts";
import { type BeatRange, selectedBeats } from "./beat-selection.ts";
import "./beat-selection.css";

const styleOf = ({ x, y, width, height }: Box) => ({ left: x, top: y, width, height });

/** Paint the same written event interval on each of its rendered lines. */
export function BeatSelection({
  page,
  geometry,
  range,
  view,
  focusRef,
}: {
  readonly page: Page;
  readonly geometry: Geometry;
  readonly range: BeatRange;
  readonly view: View;
  readonly focusRef: RefObject<HTMLDivElement | null>;
}) {
  const events = new Set(selectedBeats(page, range).map(({ cell }) => cell.event));
  if (!events.size) return null;
  const { staff, voice } = range;
  const columns = geometry.cells.filter((cell) => cell.staff === staff && cell.voice === voice);
  const eventInk = new Map<Name, NoteBox[]>();
  for (const note of geometry.notes) {
    const notes = eventInk.get(note.event);
    if (notes) notes.push(note);
    else eventInk.set(note.event, [note]);
  }
  return geometry.lines
    .filter((line) => line.staff === staff)
    .map((line) => {
      const inBar = columns.filter(({ measure }) => measure === line.measure);
      const selected = inBar.filter(({ event }) => event !== null && events.has(event));
      const first = selected[0];
      const last = selected.at(-1);
      if (!first || !last) return null;
      const previous = inBar[inBar.indexOf(first) - 1];
      const next = inBar[inBar.indexOf(last) + 1];
      const ink = (event: string | null | undefined) =>
        event ? (eventInk.get(event) ?? []).filter(({ view }) => view === line.view) : [];
      const notes = selected.flatMap(({ event }) => ink(event));
      const left = Math.max(
        line.left,
        ...ink(previous?.event).map(({ box }) => box.x + box.width),
        Math.min(previous ? (previous.x + first.x) / 2 : first.x - line.gap, ...notes.map(({ box }) => box.x - 1)),
      );
      const right = Math.min(
        line.right,
        ...ink(next?.event).map(({ box }) => box.x),
        Math.max(next ? (next.x + last.x) / 2 : last.end, ...notes.map(({ box }) => box.x + box.width + 1)),
      );
      const top = Math.min(line.top - line.gap / 2, ...notes.map(({ box }) => box.y - 1));
      const bottom = Math.max(
        line.top + (line.count - 0.5) * line.gap,
        ...notes.map(({ box }) => box.y + box.height + 1),
      );
      const focus = view === line.view && selected.find(({ event }) => event === range.focus.event);
      const focusInk = focus ? ink(focus.event)[0]?.box : undefined;
      const bounds = { x: left, y: top, width: Math.max(0, right - left), height: bottom - top };
      const marker = focus && (focusInk ?? { x: focus.x, y: line.top, width: 1, height: line.gap * line.count });
      return (
        <Fragment key={`${line.measure} ${line.view}`}>
          <div className="beat-selection" data-view={line.view} data-measure={line.measure} style={styleOf(bounds)} />
          {marker && <div className="beat-selection-focus" ref={focusRef} style={styleOf(marker)} />}
        </Fragment>
      );
    });
}
