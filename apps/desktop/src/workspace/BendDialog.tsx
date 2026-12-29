import { type Bend, isBend } from "@too-loud/notation-adapter";
import { type PointerEvent, useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { BEND_PRESETS, bendPeak, sameBend } from "../editor/bend.ts";
import type { BendDraft, Editor, EditorState, TextEditResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import { pitchText } from "../editor/words.ts";
import "./song-information.css";
import "./bend-dialog.css";

type DraftPoint = readonly [time: string, semitones: string];
type CurvePoint = Bend[number];
type SubmitResult = Exclude<TextEditResult, { kind: "applied" }>;

const TIMES = [0, 25, 50, 75, 100];
const HEIGHTS = [0, 2, 4, 6, 8, 10, 12];
const WIDTH = 544;
const HEIGHT = 222;
const LEFT = 54;
const RIGHT = 516;
const TOP = 24;
const BOTTOM = 180;
const xAt = (time: number) => LEFT + ((RIGHT - LEFT) * time) / 100;
const yAt = (height: number) => BOTTOM - ((BOTTOM - TOP) * height) / 12;
const clamp = (value: number, lower: number, upper: number) => Math.min(upper, Math.max(lower, value));

const pointDraft = ([time, height]: CurvePoint): DraftPoint => [String(time), String(height / 2)];
const numeric = (value: string) => (value.trim() ? Number(value) : NaN);
const curve = (points: readonly DraftPoint[]): Bend =>
  points.map(([time, height]) => [numeric(time), numeric(height) * 2]);

function canDraw([time, height]: CurvePoint) {
  return Number.isInteger(time) && time >= 0 && time <= 100 && Number.isInteger(height) && height >= 0 && height <= 12;
}

function addition(points: Bend): { index: number; point: DraftPoint } | null {
  if (points.length < 2 || points.length >= 4 || !points.every(canDraw)) return null;
  let gap = 1;
  let index = 0;
  let point: DraftPoint | undefined;
  for (const [current, [end, target]] of points.entries()) {
    if (current === 0) continue;
    const previous = points[current - 1];
    if (!previous) return null;
    const [start, height] = previous;
    if (end <= start) return null;
    if (end - start <= gap) continue;
    gap = end - start;
    index = current;
    const time = start + Math.floor(gap / 2);
    point = pointDraft([time, Math.round(height + ((target - height) * (time - start)) / gap)]);
  }
  return point ? { index, point } : null;
}

function dragPosition(event: PointerEvent<HTMLButtonElement>, graph: HTMLDivElement): CurvePoint {
  const box = graph.getBoundingClientRect();
  const x = ((event.clientX - box.left) * WIDTH) / box.width;
  const y = ((event.clientY - box.top) * HEIGHT) / box.height;
  return [Math.round(((x - LEFT) * 100) / (RIGHT - LEFT)), Math.round(((BOTTOM - y) * 12) / (BOTTOM - TOP))];
}

export function BendDialog({
  editor,
  basis,
  stillPlaced,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: BendDraft;
  readonly stillPlaced: (state: EditorState) => boolean;
  readonly onClose: () => void;
  readonly restoreFocus: (applied: boolean) => void;
}) {
  const [points, setPoints] = useState<readonly DraftPoint[]>(() => basis.bend?.map(pointDraft) ?? []);
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<SubmitResult | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const graph = useRef<HTMLDivElement>(null);
  const headingFocus = useRef<HTMLHeadingElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const submitting = useRef(false);
  const applied = useRef(false);
  const pointer = useRef<{ id: number; handle: HTMLButtonElement } | null>(null);
  const heading = useId();
  const context = useId();
  const help = useId();
  const feedback = useId();
  const shape = curve(points);
  const uncertain = result?.kind === "uncertain";
  const retired = result?.kind === "conflict" || result?.kind === "blocked";
  const locked = pending || uncertain || retired;
  const valid = isBend(shape);
  const maximum = Math.min(12, (127 - basis.midi) * 2);
  const validation =
    points.length === 0
      ? null
      : !valid
        ? "Use increasing times in whole percent and heights in half-semitone steps. Raise at least one point."
        : bendPeak(shape) > maximum
          ? `This note can rise by up to ${maximum / 2} semitones.`
          : null;
  const canApply = !validation && !sameBend(basis.bend, points.length ? shape : undefined);
  const extra = addition(shape);

  const finishPointer = useCallback(() => {
    const held = pointer.current;
    pointer.current = null;
    if (held?.handle.hasPointerCapture(held.id)) held.handle.releasePointerCapture(held.id);
  }, []);

  function pointerEnded(event: PointerEvent<HTMLButtonElement>) {
    if (pointer.current?.id === event.pointerId) finishPointer();
  }

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    headingFocus.current?.focus({ preventScroll: true });
    return () => {
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || Boolean(element?.contains(focused));
      finishPointer();
      element?.close();
      if (ownedFocus) restoreFocus(applied.current);
    };
  }, [finishPointer, restoreFocus]);

  function revise(next: readonly DraftPoint[]) {
    if (locked || submitting.current) return;
    if (result?.kind === "refused") setResult(null);
    setPoints(next);
  }

  function move(index: number, time: number, height: number) {
    const point = shape[index];
    const start = index === 0 ? 0 : (shape[index - 1]?.[0] ?? NaN) + 1;
    const end = index === shape.length - 1 ? 100 : (shape[index + 1]?.[0] ?? NaN) - 1;
    if (!point || !Number.isInteger(start) || !Number.isInteger(end) || start > end) return;
    const next = pointDraft([
      index === 0 || index === shape.length - 1 ? point[0] : clamp(time, start, end),
      clamp(height, 0, maximum),
    ]);
    revise(points.map((point, position) => (index === position ? next : point)));
  }

  function close() {
    if (!submitting.current && editor.finishBend(basis)) onClose();
  }

  async function submit(check: boolean) {
    if (submitting.current || retired || Boolean(uncertain) !== check || (!check && !canApply)) return;
    submitting.current = true;
    finishPointer();
    setPending(true);
    setResult(null);
    status.current?.focus();
    try {
      const answer = check
        ? await editor.checkBend(basis)
        : await editor.applyBend(basis, points.length ? shape : "off", stillPlaced);
      if (answer.kind === "applied") {
        applied.current = true;
        if (editor.finishBend(basis)) onClose();
      } else {
        setResult(answer);
      }
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }

  return (
    <dialog
      className="song-information-dialog bend-dialog"
      ref={dialog}
      aria-labelledby={heading}
      aria-describedby={context}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing) return;
        if (isSaveShortcut(event.nativeEvent)) event.preventDefault();
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat) close();
        }
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
    >
      <form
        noValidate
        onSubmit={(event) => {
          event.preventDefault();
          void submit(false);
        }}
      >
        <header className="bend-heading">
          <h2 id={heading} ref={headingFocus} tabIndex={-1}>
            Bend
          </h2>
          <p id={context}>
            {pitchText(basis.written)} · String {basis.stop.string}, fret {basis.stop.fret}
          </p>
        </header>
        <fieldset className="bend-presets" aria-label="Bend shapes">
          {BEND_PRESETS.map(({ label, points }) => (
            <button
              type="button"
              key={label}
              disabled={locked}
              aria-pressed={sameBend(shape, points)}
              onClick={() => revise(points.map(pointDraft))}
            >
              {label}
            </button>
          ))}
        </fieldset>

        <div className="bend-graph" ref={graph}>
          <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} aria-hidden="true">
            <text x={LEFT} y="14">
              Semitones
            </text>
            {HEIGHTS.map((height) => (
              <g key={height}>
                <line x1={LEFT} x2={RIGHT} y1={yAt(height)} y2={yAt(height)} />
                <text x={LEFT - 12} y={yAt(height)} dominantBaseline="middle" textAnchor="end">
                  {height / 2}
                </text>
              </g>
            ))}
            {TIMES.map((time) => (
              <g key={time}>
                <line x1={xAt(time)} x2={xAt(time)} y1={TOP} y2={BOTTOM} />
                <text x={xAt(time)} y={BOTTOM + 16} textAnchor="middle">
                  {time}%
                </text>
              </g>
            ))}
            <text x={(LEFT + RIGHT) / 2} y={HEIGHT - 8} textAnchor="middle">
              Note duration
            </text>
            {shape.length > 0 && shape.every(canDraw) && (
              <polyline points={shape.map(([time, height]) => `${xAt(time)},${yAt(height)}`).join(" ")} />
            )}
          </svg>
          {points.length === 0 && <p className="bend-empty">Choose a shape to start.</p>}
          {shape.map(
            ([time, height], index) =>
              canDraw([time, height]) && (
                <button
                  type="button"
                  // biome-ignore lint/suspicious/noArrayIndexKey: The handle keeps its ordinal while its coordinates change.
                  key={index}
                  className="bend-handle"
                  aria-label={`Point ${index + 1} handle, ${time}% at ${height / 2} semitones`}
                  aria-describedby={help}
                  disabled={locked}
                  style={{ left: `${(xAt(time) * 100) / WIDTH}%`, top: `${(yAt(height) * 100) / HEIGHT}%` }}
                  onPointerDown={(event) => {
                    if (pointer.current || event.button !== 0 || !event.isPrimary) return;
                    event.currentTarget.focus({ preventScroll: true });
                    event.currentTarget.setPointerCapture(event.pointerId);
                    pointer.current = { id: event.pointerId, handle: event.currentTarget };
                  }}
                  onPointerMove={(event) => {
                    if (graph.current && pointer.current?.id === event.pointerId) {
                      const [time, height] = dragPosition(event, graph.current);
                      move(index, time, height);
                    }
                  }}
                  onPointerUp={pointerEnded}
                  onPointerCancel={pointerEnded}
                  onLostPointerCapture={pointerEnded}
                  onKeyDown={(event) => {
                    const timeStep = Number(event.key === "ArrowRight") - Number(event.key === "ArrowLeft");
                    const heightStep = Number(event.key === "ArrowUp") - Number(event.key === "ArrowDown");
                    if (timeStep || heightStep) {
                      event.preventDefault();
                      move(index, time + timeStep, height + heightStep);
                    }
                  }}
                />
              ),
          )}
        </div>

        <p className="bend-help" id={help}>
          Drag a point or use its arrow keys. The first and last times stay fixed.
        </p>
        {points.length > 0 && (
          <div className="bend-point-list">
            <div className="bend-point-row bend-point-head" aria-hidden="true">
              <span>Point</span>
              <span>Time (%)</span>
              <span>Height (semitones)</span>
            </div>
            {points.map(([time, height], index) => {
              const endpoint = index === 0 || index === points.length - 1;
              const update = (axis: 0 | 1, value: string) =>
                revise(
                  points.map((point, row) => (row === index ? (axis === 0 ? [value, height] : [time, value]) : point)),
                );
              return (
                // biome-ignore lint/suspicious/noArrayIndexKey: Input focus stays in the same point slot during edits.
                <div className="bend-point-row" key={index}>
                  <span>{index + 1}</span>
                  <input
                    aria-label={`Point ${index + 1} time (%)`}
                    type="number"
                    step={1}
                    min={0}
                    max={100}
                    value={time}
                    readOnly={endpoint || locked}
                    onChange={(event) => update(0, event.currentTarget.value)}
                  />
                  <input
                    aria-label={`Point ${index + 1} height (semitones)`}
                    type="number"
                    step={0.5}
                    min={0}
                    max={maximum / 2}
                    value={height}
                    readOnly={locked}
                    onChange={(event) => update(1, event.currentTarget.value)}
                  />
                  {!endpoint && (
                    <button
                      type="button"
                      className="bend-remove"
                      aria-label={`Remove point ${index + 1}`}
                      disabled={locked}
                      onClick={() => revise(points.filter((_, position) => position !== index))}
                    >
                      Remove
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        <p
          className="song-information-status bend-status"
          id={feedback}
          ref={status}
          tabIndex={-1}
          role={result || validation ? "alert" : "status"}
        >
          {pending ? "Checking bend…" : (result?.message ?? validation)}
        </p>
        <div className="song-information-actions bend-actions">
          <button
            type="button"
            disabled={locked || !extra}
            onClick={() => {
              if (extra) revise([...points.slice(0, extra.index), extra.point, ...points.slice(extra.index)]);
            }}
          >
            Add point
          </button>
          <button type="button" disabled={locked || !points.length} onClick={() => revise([])}>
            Clear
          </button>
          <button className="bend-cancel" type="button" disabled={pending || uncertain} onClick={close}>
            {retired ? "Close" : "Cancel"}
          </button>
          {uncertain ? (
            <button type="button" onClick={() => void submit(true)}>
              Check edit result
            </button>
          ) : (
            !retired && (
              <button className="bend-apply" type="submit" disabled={pending || !canApply}>
                Apply
              </button>
            )
          )}
        </div>
      </form>
    </dialog>
  );
}
