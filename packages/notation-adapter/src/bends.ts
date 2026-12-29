import type { ConnectionInk } from "./connection-ink.ts";
import type { Box, Layout } from "./contract.ts";
import { type BendAttack, centerOf } from "./geometry.ts";
import { BEND_COLUMN } from "./spacing.ts";
import { mutedInk, type VoiceInk } from "./voice-ink.ts";

type Piece = Layout["pieces"][number];
const CURVE_WIDTH = 16;
const HEIGHT_STEP = 0.9;
const STRING_NUMBERS = "⓪①②③④⑤⑥⑦⑧⑨";

/** Draw the original authored coordinates in the same system as each note's painted ink. */
export function drawBends(
  attacks: readonly BendAttack[],
  systems: ReadonlyMap<number, number>,
  pieces: Piece[],
  scale: number,
  occupied: ConnectionInk,
  ink?: VoiceInk,
): void {
  const marks = new Map<number, string[]>();
  for (const { lines, system, right, tones } of attacks) {
    const index = systems.get(system);
    const piece = index === undefined ? undefined : pieces[index];
    if (index === undefined || !piece) continue;
    const group = marks.get(index) ?? [];
    marks.set(index, group);
    const connections = occupied.get(index) ?? [];
    // Staff and TAB can report different paint orders for the same attack.
    const ordered = tones.toSorted((a, b) => a.voice - b.voice || a.string - b.string);
    for (const [column, tone] of ordered.entries()) {
      const x = right + (2 + column * BEND_COLUMN) * scale - piece.box.x;
      const peak = Math.max(...tone.bend.map(([, height]) => height));
      const end = Math.min(x + BEND_COLUMN * scale, lines.right - piece.box.x);
      const labelX = x + (CURVE_WIDTH + 2.5) * scale;
      const stringLabelWidth = Math.min(30 * scale, end - labelX);
      const preferredBase = centerOf(tone.box) + 4 * scale - piece.box.y;
      // Include the string label's full width when finding clearance for a moved diagram.
      const base = clearBaseline(
        preferredBase,
        x,
        labelX + stringLabelWidth,
        peak,
        scale,
        piece.box.height,
        connections,
      );
      const path = tone.bend
        .map(
          ([time, height], point) =>
            `${point === 0 ? "M" : "L"}${x + (CURVE_WIDTH * scale * time) / 100} ${base - height * HEIGHT_STEP * scale}`,
        )
        .join(" ");
      const color = mutedInk(ink, lines.staff, tone.voice)?.dim.rgba ?? "#000";
      const showString = lines.view === "staff" || base !== preferredBase;
      const string = showString ? (STRING_NUMBERS[tone.string] ?? "") : "";
      const labelWidth = showString ? stringLabelWidth : Math.min(24 * scale, stringLabelWidth);
      const amount = `${string}${50 * peak}¢`;
      const baseline = `M${x} ${base} h${CURVE_WIDTH * scale}`;
      group.push(
        `<g data-bend="${escapeAttribute(tone.note)}" data-view="${lines.view}" aria-hidden="true" pointer-events="none">` +
          `<path d="${baseline}" fill="none" stroke="${color}" stroke-width="${0.65 * scale}" stroke-dasharray="${scale} ${1.4 * scale}"/>` +
          `<path data-bend-curve="" d="${path}" fill="none" stroke="${color}" stroke-width="${1.25 * scale}" stroke-linecap="round" stroke-linejoin="round"/>` +
          `<text x="${labelX}" y="${base - 1.5 * scale}" fill="${color}" font-family="sans-serif" font-size="${9.5 * scale}" textLength="${labelWidth}" lengthAdjust="spacingAndGlyphs" style="paint-order:stroke;stroke:var(--paper, white);stroke-width:${2 * scale}px;stroke-linejoin:round">${amount}</text></g>`,
      );
    }
  }
  for (const [index, group] of marks) {
    const piece = pieces[index];
    if (piece) pieces[index] = { ...piece, svg: piece.svg.replace(/<\/svg>$/, `${group.join("")}</svg>`) };
  }
}

/** Slide a blocked diagram to the closest free vertical position in its reserved column. */
function clearBaseline(
  base: number,
  left: number,
  right: number,
  peak: number,
  scale: number,
  height: number,
  occupied: readonly Box[],
): number {
  // The text and its paper-colored outline can be taller than a shallow contour.
  const top = Math.max(12, peak * HEIGHT_STEP + 1) * scale;
  const bottom = 2 * scale;
  const gap = 1.5 * scale;
  const blocked = occupied
    .filter((box) => box.x < right + gap && box.x + box.width > left - gap)
    .map((box) => ({ low: box.y - bottom - gap, high: box.y + box.height + top + gap }));
  const open = (y: number): boolean => blocked.every(({ low, high }) => y <= low || y >= high);
  if (open(base)) return base;

  let nearest = base;
  let distance = Infinity;
  for (const { low, high } of blocked) {
    for (const candidate of [low, high]) {
      if (candidate < top || candidate > height - bottom || !open(candidate)) continue;
      const shift = Math.abs(candidate - base);
      if (shift < distance) {
        nearest = candidate;
        distance = shift;
      }
    }
  }
  return nearest;
}

function escapeAttribute(name: string): string {
  return name.replaceAll("&", "&amp;").replaceAll('"', "&quot;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}
