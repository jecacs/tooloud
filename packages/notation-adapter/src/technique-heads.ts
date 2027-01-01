import { model, type platform, type rendering } from "@coderline/alphatab/core";
import { type AccidentalPlan, planAccidentals } from "./accidentals.ts";
import { isSingleNoteArticulation, pickingSlashes } from "./fretted-techniques.ts";
import type { Drawing, DrawnBar } from "./model.ts";
import { compare, fraction } from "./written-time.ts";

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
  readonly staff: { readonly barRenderers: readonly StaffRenderer[] };
  readonly bar: model.Bar;
  readonly index: number;
  readonly smuflMetrics: {
    readonly accidentalPadding: number;
    readonly glyphWidths: ReadonlyMap<number, number>;
    readonly glyphHeights: ReadonlyMap<number, number>;
    readonly glyphTop: ReadonlyMap<number, number>;
    readonly stemThickness: number;
  };
  getNoteY(note: model.Note, position: number): number;
  hasStem(beat: model.Beat): boolean;
  paintBeamingStem(beat: model.Beat, y: number, x: number, top: number, bottom: number, canvas: platform.ICanvas): void;
  addBeatGlyph(beat: BeatGlyph): void;
  createBeatGlyphs(): void;
  getChordNoteHeadInfo(start: number, direction: number): SharedHeads;
}

interface BeatGlyph {
  readonly beat: model.Beat;
  readonly preNotes: PreNotes | null;
  readonly onNotes: {
    x: number;
    readonly onTimeX: number;
    noteHeads: { readonly x: number; _alignNoteHeadsGroup(group: HeadGroup): void };
    _createNoteGlyphs(): void;
    _createNoteHeadGlyph(note: model.Note): Head;
  };
  updateWidth(): void;
}

interface PreNotes {
  readonly width: number;
  readonly glyphs: readonly unknown[] | null;
  readonly accidentals: AccidentalGroup | null;
  placeSpacing(width: number): void;
  _createAccidentalGlyph(note: model.Note, group: AccidentalGroup | null): AccidentalGroup | null;
}

interface AccidentalGlyph {
  x: number;
  readonly y: number;
  paint(x: number, y: number, canvas: platform.ICanvas): void;
}

interface AccidentalGroup {
  readonly x: number;
  readonly width: number;
  glyphs: AccidentalGlyph[] | null;
  applyInitialNotePadding: boolean;
  doLayout(): void;
}

interface Head {
  readonly note: model.Note | null;
  readonly steps: number;
  readonly colorOverride?: model.Color;
  readonly centerOnStem: boolean;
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
  readonly correctNotesMinX: number;
  readonly correctNotesWidth: number;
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
        if (barSigns) applyPlannedAccidentals(body, barSigns.signs);
        const hasMarks = bars.has(bar);
        if (hasMarks || barSigns?.conflicts.length || barSigns?.tieSigns)
          decorateBar(body, drawing, marked, hasMarks, barSigns);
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

function decorateBar(
  renderer: StaffRenderer,
  drawing: Drawing,
  marked: ReadonlySet<model.Note>,
  hasMarks: boolean,
  plan?: AccidentalPlan,
): void {
  const conflicts = new Map<model.Note, AccidentalPlan["conflicts"][number]>();
  for (const slot of plan?.conflicts ?? []) {
    for (const { note } of slot.attacks) conflicts.set(note, slot);
  }
  const needsHeadLayout = hasMarks || conflicts.size > 0;
  const shareRoom = (a: Head, b: Head): boolean => {
    if (Math.abs(a.steps - b.steps) > 1) return false;
    if ((a.note && marked.has(a.note)) || (b.note && marked.has(b.note))) return true;
    if (!a.note || !b.note) return false;
    const conflict = conflicts.get(a.note);
    return (
      conflict !== undefined &&
      conflict === conflicts.get(b.note) &&
      drawing.notes.get(a.note)?.view.written?.alteration !== drawing.notes.get(b.note)?.view.written?.alteration
    );
  };
  const containers = new Map<model.Beat, BeatGlyph>();
  const attachments = new Map<model.Beat, readonly Attachment[]>();
  const accidentalGlyphs = new Map<model.Note, AccidentalGlyph>();
  const shiftedHeads = new WeakSet<Head>();
  const addBeat = renderer.addBeatGlyph;
  renderer.addBeatGlyph = (beat) => {
    const conflictSigns = beat.beat.notes.filter((note) => conflicts.has(note) && plan?.signs.get(note));
    const tieSigns = plan?.tieSigns;
    if (conflictSigns.length || beat.beat.notes.some((note) => tieSigns?.inSystem.has(note)))
      decorateAccidentalGlyphs(renderer, beat.preNotes, conflictSigns, accidentalGlyphs, tieSigns);
    if (needsHeadLayout && !beat.beat.isEmpty && !beat.beat.isRest) {
      containers.set(beat.beat, beat);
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
          separateHeads(group, shareRoom, shiftedHeads);
          for (const glyph of glyphs) glyph.group = group;
          attachments.set(beat.beat, glyphs);
        };
      };
    }
    addBeat.call(renderer, beat);
  };
  if (plan?.conflicts.length) {
    const createBeats = renderer.createBeatGlyphs;
    renderer.createBeatGlyphs = () => {
      createBeats.call(renderer);
      const bar = drawing.bars.get(renderer.bar);
      if (!bar) throw new Error("Missing projected bar for the accidental columns.");
      separateAccidentalColumns(
        bar,
        plan.conflicts,
        containers,
        attachments,
        accidentalGlyphs,
        renderer.smuflMetrics.accidentalPadding,
      );
    };
  }
  if (!needsHeadLayout) return;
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
        separateVoices(heads, shareRoom);
      };
    }
    return heads;
  };
}

function decorateAccidentalGlyphs(
  renderer: StaffRenderer,
  preNotes: PreNotes | null,
  conflictSigns: readonly model.Note[],
  glyphs: Map<model.Note, AccidentalGlyph>,
  ties?: AccidentalPlan["tieSigns"],
): void {
  if (!preNotes || typeof preNotes._createAccidentalGlyph !== "function") {
    throw new Error("alphaTab 1.9.0 score rendering requires the native pre-note accidental glyph.");
  }
  const create = preNotes._createAccidentalGlyph;
  preNotes._createAccidentalGlyph = (note, group) => {
    const first = group?.glyphs?.length ?? 0;
    const result = create.call(preNotes, note, group);
    const whenOnSystem = ties?.inSystem.get(note);
    const conflicting = conflictSigns.includes(note);
    if (whenOnSystem === undefined && !conflicting) return result;
    // The pinned renderer appends the primary sign before any harmonic helper.
    const glyph = result?.glyphs?.[first];
    if (!glyph) throw new Error("alphaTab did not create a planned accidental glyph.");
    if (conflicting) glyphs.set(note, glyph);
    if (ties && whenOnSystem !== undefined) {
      const paint = glyph.paint;
      glyph.paint = (...args) => {
        // A measured bar can move to a new system. Check the staff that actually paints it.
        const sameSystem = renderer.staff.barRenderers[renderer.index - 1]?.bar === ties.source;
        if (sameSystem === whenOnSystem) paint.apply(glyph, args);
      };
    }
    return result;
  };
}

interface AccidentalPrefix {
  readonly container: BeatGlyph;
  readonly preNotes: PreNotes;
  readonly leftHead: number;
}

/** Pack signs together at a conflicting exact onset, before alphaTab registers the beat springs. */
function separateAccidentalColumns(
  drawing: DrawnBar,
  conflicts: AccidentalPlan["conflicts"],
  containers: ReadonlyMap<model.Beat, BeatGlyph>,
  attachments: ReadonlyMap<model.Beat, readonly Attachment[]>,
  accidentalGlyphs: ReadonlyMap<model.Note, AccidentalGlyph>,
  padding: number,
): void {
  const ordered = [...conflicts].sort(byOnset);
  const attacks = drawing.bar.voices
    .flatMap(({ cells }, voice) =>
      cells.flatMap((cell, index) => {
        const beat = drawing.beats[voice]?.[index];
        return beat && cell.kind === "notes" ? [{ beat, onset: fraction(cell.onset) }] : [];
      }),
    )
    .sort(byOnset);
  let cursor = 0;
  for (const [index, slot] of ordered.entries()) {
    const next = ordered[index + 1];
    if (next && compare(slot.onset, next.onset) === 0n) continue;
    const prefixes: AccidentalPrefix[] = [];
    const owners = new Map<AccidentalGlyph, number>();
    let edge = Infinity;
    for (let attack = attacks[cursor]; attack && compare(attack.onset, slot.onset) <= 0n; attack = attacks[cursor]) {
      cursor++;
      if (compare(attack.onset, slot.onset) !== 0n) continue;
      const container = containers.get(attack.beat);
      if (!container) continue;
      const { preNotes, onNotes } = container;
      let leftHead = Infinity;
      for (const { note, head, group } of attachments.get(attack.beat) ?? []) {
        const x = headLeft(head) + (group?.multiVoiceShiftX ?? 0) + onNotes.noteHeads.x - onNotes.onTimeX;
        leftHead = Math.min(leftHead, x);
        const glyph = accidentalGlyphs.get(note);
        if (glyph) owners.set(glyph, x);
      }
      edge = Math.min(edge, leftHead);
      if (preNotes?.glyphs?.length) prefixes.push({ container, preNotes, leftHead });
    }
    packOnsetAccidentals(prefixes, owners, edge, padding);
  }
}

function packOnsetAccidentals(
  prefixes: AccidentalPrefix[],
  owners: ReadonlyMap<AccidentalGlyph, number>,
  leftHead: number,
  padding: number,
): void {
  const exemplar = prefixes.find(({ preNotes }) => preNotes.accidentals)?.preNotes.accidentals;
  if (!exemplar) return;
  const glyphs = prefixes.flatMap(({ preNotes }) => preNotes.accidentals?.glyphs ?? []);
  orderOnsetAccidentals(glyphs, owners);
  // Measure one native column group, leaving each glyph in its own group for paint.
  const measured: AccidentalGroup = Object.create(exemplar);
  measured.glyphs = glyphs;
  measured.applyInitialNotePadding = prefixes.some(({ preNotes }) => preNotes.accidentals?.applyInitialNotePadding);
  measured.doLayout();
  // Leave one more unit of native padding between occupied columns for the painted edges.
  const columns = [...new Set(glyphs.map(({ x }) => x))].sort((a, b) => a - b);
  const extraByColumn = new Map(columns.map((x, index) => [x, index * padding]));
  for (const glyph of glyphs) glyph.x += extraByColumn.get(glyph.x) ?? 0;
  const span = measured.width + padding * Math.max(0, columns.length - 1);
  const signsLeft = leftHead - padding - span;
  let effectsEdge = signsLeft - padding;
  prefixes.sort((a, b) => b.leftHead - a.leftHead);
  for (const { container, preNotes } of prefixes) {
    const signs = preNotes.accidentals;
    const effectsWidth = signs?.x ?? preNotes.width;
    const right = -container.onNotes.onTimeX;
    // Replace each private sign width with the same onset span. The spring takes the maximum.
    const withoutSigns = preNotes.width - (signs?.width ?? 0);
    const left = Math.min(right - withoutSigns, effectsWidth > 0 ? effectsEdge - effectsWidth : signsLeft);
    resizePrefix(container, preNotes, right - left - preNotes.width);
    if (effectsWidth > 0) effectsEdge = left - padding;
    if (!signs) continue;
    const offset = signsLeft - (left + signs.x);
    for (const glyph of signs.glyphs ?? []) glyph.x += offset;
  }
}

/** Native packing is stable by staff height and assigns the rightmost columns first. */
function orderOnsetAccidentals(glyphs: AccidentalGlyph[], owners: ReadonlyMap<AccidentalGlyph, number>): void {
  const rows = new Map<number, { index: number; glyph: AccidentalGlyph; headX: number }[]>();
  for (const [index, glyph] of glyphs.entries()) {
    const headX = owners.get(glyph);
    if (headX === undefined) continue;
    const item = { index, glyph, headX };
    const row = rows.get(glyph.y);
    if (row) row.push(item);
    else rows.set(glyph.y, [item]);
  }
  for (const row of rows.values()) {
    if (row.length < 2) continue;
    const ordered = [...row].sort((a, b) => b.headX - a.headX);
    for (const [rank, { index, glyph }] of row.entries()) glyphs[index] = ordered[rank]?.glyph ?? glyph;
  }
}

function resizePrefix(container: BeatGlyph, preNotes: PreNotes, extra: number): void {
  if (!extra) return;
  preNotes.placeSpacing(extra);
  container.onNotes.x += extra;
  container.updateWidth();
}

function byOnset(a: { onset: ReturnType<typeof fraction> }, b: { onset: ReturnType<typeof fraction> }): number {
  const order = compare(a.onset, b.onset);
  return order < 0n ? -1 : order > 0n ? 1 : 0;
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

function headLeft(head: Head): number {
  return head.x + head.offsetX - (head.centerOnStem ? head.width / 2 : 0);
}

function groupHeads({ correctNotes, displacedNotes }: HeadGroup): Head[] {
  return [...correctNotes, ...(displacedNotes ?? [])];
}

/** An unison can share a head only when neither tone has its own mark. */
function separateHeads(group: HeadGroup, shareRoom: (a: Head, b: Head) => boolean, shiftedHeads: WeakSet<Head>): void {
  const heads = groupHeads(group).sort((a, b) => headLeft(a) - headLeft(b));
  for (const [index, head] of heads.entries()) {
    const aligned = head.x;
    for (let at = 0; at < index; at++) {
      const other = heads[at];
      if (other && shareRoom(head, other)) head.x += Math.max(0, headLeft(other) + other.width + 2 - headLeft(head));
    }
    if (head.x !== aligned) shiftedHeads.add(head);
    else shiftedHeads.delete(head);
    group.maxX = Math.max(group.maxX, headLeft(head) + head.width);
  }
}

function separateVoices({ upGroup, downGroup }: SharedHeads, shareRoom: (a: Head, b: Head) => boolean): void {
  if (!upGroup || !downGroup) return;
  const [left, right] =
    upGroup.multiVoiceShiftX <= downGroup.multiVoiceShiftX ? [upGroup, downGroup] : [downGroup, upGroup];
  const leftHeads = groupHeads(left);
  const rightHeads = groupHeads(right);
  // Native chord layout aligns each direction by its correct-side head anchor.
  const leftAnchor = left.correctNotesMinX + left.correctNotesWidth / 2;
  const rightAnchor = right.correctNotesMinX + right.correctNotesWidth / 2;
  // Use one side for the whole stem group, so clearing one tone cannot move another mark inside its head.
  for (const a of leftHeads) {
    for (const b of rightHeads) {
      if (shareRoom(a, b)) {
        const leftEnd = headLeft(a) - leftAnchor + left.multiVoiceShiftX + a.width;
        right.multiVoiceShiftX = Math.max(right.multiVoiceShiftX, leftEnd - (headLeft(b) - rightAnchor) + 2);
      }
    }
  }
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
