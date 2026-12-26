import type { Box } from "@too-loud/notation-adapter";

export function sheetClient(sheet: HTMLElement): Box {
  const { left, top } = sheet.getBoundingClientRect();
  return { x: left + sheet.clientLeft, y: top + sheet.clientTop, width: sheet.clientWidth, height: sheet.clientHeight };
}

/** A fitting span moves only at its edges. A wide bar follows the painted line. */
export function revealOffset(first: number, last: number, start: number, room: number, at?: number): number {
  if (room <= 0) return 0;
  if (last - first > room) {
    if (at === undefined) return first - start;
    const margin = Math.min(16, room / 2);
    first = at - margin;
    last = at + margin;
  }
  if (first < start) return first - start;
  if (last > start + room) return last - start - room;
  return 0;
}

export function clipScroll(element: HTMLElement, left: number, top: number): void {
  const x = Math.max(0, Math.min(left, element.scrollWidth - element.clientWidth));
  const y = Math.max(0, Math.min(top, element.scrollHeight - element.clientHeight));
  if (Math.abs(x - element.scrollLeft) > 0.5) element.scrollLeft = x;
  if (Math.abs(y - element.scrollTop) > 0.5) element.scrollTop = y;
}
