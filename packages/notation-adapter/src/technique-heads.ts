import { model, type platform, type rendering } from "@coderline/alphatab/core";
import { planAccidentals } from "./accidentals.ts";
import { isSingleNoteArticulation, pickingSlashes } from "./fretted-techniques.ts";
import type { Drawing } from "./model.ts";

// The pinned renderer exposes the bar factory through the page layout so we can
// choose the accidentals and attach technique ink before it measures the chord.
interface StaffFactory {
  readonly staffId: string;
  create(renderer: rendering.ScoreRenderer, bar: model.Bar): StaffRenderer;
}

interface StaffRenderer {
  readonly accidentalHelper?: {
    applyAccidental(note: model.Note): model.AccidentalType;
  };
  readonly smuflMetrics: {
    readonly glyphWidths: ReadonlyMap<number, number>;
    readonly glyphHeights: ReadonlyMap<number, number>;
    readonly glyphTop: ReadonlyMap<number, number>;
    readonly stemThickness: number;
  };
  getNoteY(note: model.Note, position: number): number;
  hasStem(beat: model.Beat): boolean;
  paintBeamingStem(beat: model.Beat, y: number, x: number, top: number, bottom: number, canvas: platform.ICanvas): void;
  addBeatGlyph(beat: BeatGlyph): void;
  getChordNoteHeadInfo(start: number, direction: number): SharedHeads;
}

interface BeatGlyph {
  readonly beat: model.Beat;
  readonly onNotes: {
    noteHeads: { _alignNoteHeadsGroup(group: HeadGroup): void };
    _createNoteGlyphs(): void;
    _createNoteHeadGlyph(note: model.Note): Head;
  };
}

interface Head {
  readonly note: model.Note | null;
  readonly steps: number;
  readonly colorOverride?: model.Color;
  x: number;
  y: number;
  width: number;
  height: number;
  offsetX: number;
  doLayout(): void;
  getStemX(metrics: unknown, direction: number): number;
  paint(x: number, y: number, canvas: platform.ICanvas): void;
}

interface HeadGroup {
  readonly correctNotes: readonly Head[];
  readonly displacedNotes: readonly Head[] | null;
  readonly stemX: number;
  maxX: number;
  multiVoiceShiftX: number;
}

interface SharedHeads {
  readonly upGroup: HeadGroup | null;
  readonly downGroup: HeadGroup | null;
  finish(metrics: unknown): void;
}

interface StaffLayout {
  createEmptyStaffSystem(index: number): { readonly allStaves: readonly { _factory: StaffFactory }[] };
}

export const GHOST_HEAD_PADDING = 4;

export function decorateStaffBars(renderer: rendering.ScoreRenderer, drawing: Drawing): void {
  const marked = new Set<model.Note>();
  const bars = new Set<model.Bar>();
  for (const [note, { view }] of drawing.notes) {
    if (!isSingleNoteArticulation(view.articulation)) continue;
    marked.add(note);
    bars.add(note.beat.voice.bar);
  }
  const signs = planAccidentals(drawing);
  if (!bars.size && !signs.size) return;

  const { layout } = renderer as unknown as { readonly layout: StaffLayout };
  const createSystem = layout.createEmptyStaffSystem;
  layout.createEmptyStaffSystem = (index) => {
    const system = createSystem.call(layout, index);
    for (const staff of system.allStaves) {
      const factory = staff._factory;
      if (factory.staffId !== "score") continue;
      const decorated: StaffFactory = Object.create(factory);
      decorated.create = (owner, bar) => {
        const body = factory.create(owner, bar);
        const barSigns = signs.get(bar);
        if (barSigns) applyPlannedAccidentals(body, barSigns);
        if (bars.has(bar)) decorateBar(body, drawing, marked);
        return body;
      };
      staff._factory = decorated;
    }
    return system;
  };
}

function applyPlannedAccidentals(
  { accidentalHelper }: StaffRenderer,
  signs: ReadonlyMap<model.Note, model.AccidentalType>,
): void {
  if (!accidentalHelper || typeof accidentalHelper.applyAccidental !== "function") {
    throw new Error(
      "alphaTab 1.9.0 score rendering requires accidentalHelper.applyAccidental. Check the renderer version and adapter.",
    );
  }
  const apply = accidentalHelper.applyAccidental;
  accidentalHelper.applyAccidental = (note) => {
    // AlphaTab still registers the native staff steps, ranges and beam geometry.
    const native = apply.call(accidentalHelper, note);
    return signs.get(note) ?? native;
  };
}

function decorateBar(renderer: StaffRenderer, drawing: Drawing, marked: ReadonlySet<model.Note>): void {
  const attachments = new Map<model.Beat, readonly Attachment[]>();
  const shiftedHeads = new WeakSet<Head>();
  const addBeat = renderer.addBeatGlyph;
  renderer.addBeatGlyph = (beat) => {
    if (!beat.beat.isEmpty && !beat.beat.isRest) {
      const { onNotes } = beat;
      const glyphs: Attachment[] = [];
      const createHead = onNotes._createNoteHeadGlyph;
      onNotes._createNoteHeadGlyph = (note) => {
        const head = createHead.call(onNotes, note);
        const kind = drawing.notes.get(note)?.view.articulation;
        const mark = staffMark(kind, renderer.smuflMetrics);
        const attachment: Attachment = { note, head, mark };
        glyphs.push(attachment);
        decorateHead(head, note.id, mark, () => {
          if (!renderer.hasStem(note.beat)) return;
          const thickness = renderer.smuflMetrics.stemThickness;
          const junction = junctionOf(attachment, shiftedHeads, thickness);
          if (junction) return { side: junction.side, thickness };
        });
        return head;
      };
      const createHeads = onNotes._createNoteGlyphs;
      onNotes._createNoteGlyphs = () => {
        glyphs.length = 0;
        createHeads.call(onNotes);
        const chord = onNotes.noteHeads;
        const align = chord._alignNoteHeadsGroup;
        chord._alignNoteHeadsGroup = (group) => {
          align.call(chord, group);
          separateHeads(group, marked, shiftedHeads);
          for (const glyph of glyphs) glyph.group = group;
          attachments.set(beat.beat, glyphs);
        };
      };
    }
    addBeat.call(renderer, beat);
  };
  attachStems(renderer, attachments, shiftedHeads);
  const sharedHeads = renderer.getChordNoteHeadInfo;
  const bound = new WeakSet<SharedHeads>();
  renderer.getChordNoteHeadInfo = (start, direction) => {
    const heads = sharedHeads.call(renderer, start, direction);
    if (!bound.has(heads)) {
      bound.add(heads);
      const finish = heads.finish;
      let finished = false;
      heads.finish = (metrics) => {
        finish.call(heads, metrics);
        if (finished) return;
        finished = true;
        separateVoices(heads, marked);
      };
    }
    return heads;
  };
}

interface Attachment {
  readonly note: model.Note;
  readonly head: Head;
  readonly mark: StaffMark | undefined;
  group?: HeadGroup;
}

interface Junction {
  readonly from: number;
  readonly to: number;
  readonly side: -1 | 1;
}

/** Shared by head and stem painting, in the measured coordinates relative to the stem. */
function junctionOf(
  { head, mark, group }: Attachment,
  shiftedHeads: WeakSet<Head>,
  thickness: number,
): Junction | undefined {
  if (!group || (!mark?.left && !shiftedHeads.has(head))) return;
  const left = head.x + head.offsetX - group.stemX;
  const bodyWidth = head.width - (mark?.left ?? 0) - (mark?.right ?? 0);
  const right = left + bodyWidth;
  const inset = bodyWidth / 4;
  if (right < -thickness / 2) return { from: right - inset, to: 0, side: 1 };
  if (left > thickness * 1.5) return { from: thickness, to: left + inset, side: -1 };
}

/** Join heads to the stem alphaTab actually paints, in its final beam and voice geometry. */
function attachStems(
  renderer: StaffRenderer,
  attachments: ReadonlyMap<model.Beat, readonly Attachment[]>,
  shiftedHeads: WeakSet<Head>,
): void {
  const paint = renderer.paintBeamingStem;
  const thickness = renderer.smuflMetrics.stemThickness;
  renderer.paintBeamingStem = (beat, barY, x, top, bottom, canvas) => {
    const junctions: { from: number; to: number; y: number }[] = [];
    for (const attachment of attachments.get(beat) ?? []) {
      const junction = junctionOf(attachment, shiftedHeads, thickness);
      if (!junction) continue;
      const y = barY + renderer.getNoteY(attachment.note, 2) - thickness / 2;
      // A group's voice displacement is already in x.
      junctions.push({ from: x + junction.from, to: x + junction.to, y });
      top = Math.min(top, y);
      bottom = Math.max(bottom, y + thickness);
    }
    if (!junctions.length) return paint.call(renderer, beat, barY, x, top, bottom, canvas);
    // Draw the short junctions while the native stem painter has applied this beat's own ink.
    const fill = canvas.fillRect;
    canvas.fillRect = (left, y, width, height) => {
      fill.call(canvas, left, y, width, height);
      for (const join of junctions) fill.call(canvas, join.from, join.y, join.to - join.from, thickness);
    };
    try {
      paint.call(renderer, beat, barY, x, top, bottom, canvas);
    } finally {
      canvas.fillRect = fill;
    }
  };
}

function groupHeads({ correctNotes, displacedNotes }: HeadGroup): Head[] {
  return [...correctNotes, ...(displacedNotes ?? [])];
}

/** An unison can share a head only when neither tone has its own mark. */
function separateHeads(group: HeadGroup, marked: ReadonlySet<model.Note>, shiftedHeads: WeakSet<Head>): void {
  const heads = groupHeads(group).sort((a, b) => a.x - b.x);
  for (const [index, head] of heads.entries()) {
    const aligned = head.x;
    for (let at = 0; at < index; at++) {
      const other = heads[at];
      if (other && shareHeadRoom(head, other, marked)) head.x = Math.max(head.x, other.x + other.width + 2);
    }
    if (head.x !== aligned) shiftedHeads.add(head);
    else shiftedHeads.delete(head);
    group.maxX = Math.max(group.maxX, head.x + head.width);
  }
}

function separateVoices({ upGroup, downGroup }: SharedHeads, marked: ReadonlySet<model.Note>): void {
  if (!upGroup || !downGroup) return;
  const [left, right] =
    upGroup.multiVoiceShiftX <= downGroup.multiVoiceShiftX ? [upGroup, downGroup] : [downGroup, upGroup];
  const leftHeads = groupHeads(left);
  const rightHeads = groupHeads(right);
  // Use one side for the whole stem group, so clearing one tone cannot move another mark inside its head.
  for (const a of leftHeads) {
    for (const b of rightHeads) {
      if (shareHeadRoom(a, b, marked)) {
        right.multiVoiceShiftX = Math.max(right.multiVoiceShiftX, a.x + left.multiVoiceShiftX + a.width - b.x + 2);
      }
    }
  }
}

function shareHeadRoom(a: Head, b: Head, marked: ReadonlySet<model.Note>): boolean {
  return (
    Math.abs(a.steps - b.steps) <= 1 &&
    ((a.note !== null && marked.has(a.note)) || (b.note !== null && marked.has(b.note)))
  );
}

interface GhostGap {
  readonly side: Junction["side"];
  readonly thickness: number;
}

interface StaffMark {
  readonly left: number;
  readonly right: number;
  paint(x: number, y: number, width: number, height: number, canvas: platform.ICanvas, gap?: GhostGap): void;
}

function decorateHead(head: Head, id: number, mark: StaffMark | undefined, ghostGap: () => GhostGap | undefined): void {
  let bodyWidth = 0;
  if (mark) {
    const layout = head.doLayout;
    head.doLayout = () => {
      layout.call(head);
      bodyWidth = head.width;
      head.width += mark.left + mark.right;
    };
    head.offsetX += mark.left;
    const stemX = head.getStemX;
    head.getStemX = (metrics, direction) => stemX.call(head, metrics, direction) + (direction === 0 ? mark.left : 0);
  }
  const paint = head.paint;
  head.paint = (x, y, canvas) => {
    canvas.beginGroup(`tl-head-${id}`);
    paint.call(head, x, y, canvas);
    if (mark) {
      const color = canvas.color;
      canvas.color = head.colorOverride ?? color;
      // Head content precedes the native stem. The measured junction is already known here.
      mark.paint(
        x + head.x + mark.left,
        y + head.y,
        bodyWidth,
        head.height,
        canvas,
        mark.left ? ghostGap() : undefined,
      );
      canvas.color = color;
    }
    canvas.endGroup();
  };
}

function staffMark(kind: unknown, metrics: StaffRenderer["smuflMetrics"]): StaffMark | undefined {
  if (!isSingleNoteArticulation(kind)) return;
  if (kind === "ghost") return { left: GHOST_HEAD_PADDING, right: GHOST_HEAD_PADDING, paint: parentheses };
  const slashes = pickingSlashes(kind);
  const symbol =
    kind === "artificialHarmonic"
      ? model.MusicFontSymbol.NoteheadDiamondWhiteWide
      : slashes
        ? model.MusicFontSymbol.Tremolo1 + slashes - 1
        : null;
  if (symbol === null) return;
  const scale = 0.6;
  const gap = 3;
  const width = (metrics.glyphWidths.get(symbol) ?? 0) * scale;
  const height = metrics.glyphHeights.get(symbol) ?? 0;
  const top = metrics.glyphTop.get(symbol) ?? 0;
  return {
    left: 0,
    right: gap + width,
    paint(x, y, bodyWidth, _height, canvas) {
      canvas.fillMusicFontSymbol(x + bodyWidth + gap, y + (top - height / 2) * scale, scale, symbol, false);
    },
  };
}

function parentheses(
  x: number,
  y: number,
  width: number,
  height: number,
  canvas: platform.ICanvas,
  gap?: GhostGap,
): void {
  const half = height / 2;
  const line = canvas.lineWidth;
  const stroke = 1;
  canvas.lineWidth = stroke;
  for (const [at, side] of [
    [x - 1, -1],
    [x + width + 1, 1],
  ] as const) {
    const bend = side * 4;
    canvas.beginPath();
    canvas.moveTo(at, y - half);
    if (gap?.side === side) {
      // The quadratic's y is linear in t. Keep its original curve above and below the junction,
      // including half of each stroke's thickness and a small visible space on either edge.
      const clearance = (gap.thickness + stroke) / 2 + 0.5;
      const t = (half - clearance) / height;
      const endX = at + 2 * bend * t * (1 - t);
      canvas.quadraticCurveTo(at + bend * t, y - half + half * t, endX, y - clearance);
      canvas.moveTo(endX, y + clearance);
      canvas.quadraticCurveTo(at + bend * t, y + half - half * t, at, y + half);
    } else {
      canvas.quadraticCurveTo(at + bend, y, at, y + half);
    }
    canvas.stroke();
  }
  canvas.lineWidth = line;
}
