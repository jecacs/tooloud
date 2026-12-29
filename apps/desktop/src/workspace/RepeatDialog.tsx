import { type RepeatSection, validRepeatSection } from "@too-loud/notation-adapter";
import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Editor, EditorState, RepeatDraft, TextEditResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import { repeatEdit } from "../editor/repeats.ts";
import "./song-information.css";

const countedFields = [
  ["start", "Start bar"],
  ["end", "End bar"],
  ["times", "Total plays"],
] as const;
const alternateFields = [
  ["start", "Start bar"],
  ["first", "First ending starts at bar"],
  ["second", "Second ending starts at bar"],
  ["last", "Last bar"],
] as const;

type Choice = RepeatSection | "off";
type RepeatType = RepeatSection["kind"] | "off";
type CountedFields = Record<(typeof countedFields)[number][0], string>;
type AlternateFields = Record<(typeof alternateFields)[number][0], string>;
type Result = Exclude<TextEditResult, { kind: "applied" }>;

function initialCounted({ existing, number }: RepeatDraft): CountedFields {
  const section = existing?.kind === "counted" ? existing : { start: number, end: number, times: 2 };
  return { start: String(section.start), end: String(section.end), times: String(section.times) };
}

function initialAlternate({ existing, number, measureCount }: RepeatDraft): AlternateFields {
  // Use the nearest covering three bars even at either edge of the written score.
  const start = Math.max(1, Math.min(number - 1, measureCount - 2));
  const section =
    existing?.kind === "alternate" ? existing : { start, first: start + 1, second: start + 2, last: start + 2 };
  return {
    start: String(section.start),
    first: String(section.first),
    second: String(section.second),
    last: String(section.last),
  };
}

function readChoice(kind: RepeatType, counted: CountedFields, alternate: AlternateFields): Choice {
  if (kind === "off") return "off";
  if (kind === "counted")
    return { kind, start: Number(counted.start), end: Number(counted.end), times: Number(counted.times) };
  return {
    kind,
    start: Number(alternate.start),
    first: Number(alternate.first),
    second: Number(alternate.second),
    last: Number(alternate.last),
  };
}

function repeatEnd(section: RepeatSection) {
  return section.kind === "counted" ? section.end : section.last;
}

const bars = (start: number, end: number) => (start === end ? `bar ${start}` : `bars ${start}–${end}`);

function passes(choice: Choice, existing: RepeatSection | null) {
  if (choice === "off" && existing)
    return `Remove the repeat signs from ${bars(existing.start, repeatEnd(existing))}. These bars will play once in written order.`;
  if (choice === "off") return "";
  if (choice.kind === "counted") return `Play ${bars(choice.start, choice.end)} ${choice.times} times in total.`;
  const body = bars(choice.start, choice.first - 1);
  return `Pass 1 plays ${body}, then ${bars(choice.first, choice.second - 1)} (first ending). Pass 2 plays ${body}, then ${bars(choice.second, choice.last)} (second ending).`;
}

export function RepeatDialog({
  editor,
  basis,
  placed,
  stillPlaced,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: RepeatDraft;
  readonly placed: boolean;
  readonly stillPlaced: (state: EditorState) => boolean;
  readonly onClose: () => void;
  readonly restoreFocus: (applied: boolean, dialog: HTMLDialogElement) => void;
}) {
  const [kind, setKind] = useState<RepeatType>(
    basis.existing?.kind ?? (basis.tool === "ending" && basis.measureCount >= 3 ? "alternate" : "counted"),
  );
  const [counted, setCounted] = useState(() => initialCounted(basis));
  const [alternate, setAlternate] = useState(() => initialAlternate(basis));
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<Result | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLSelectElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const submitting = useRef(false);
  const applied = useRef(false);
  const heading = useId();
  const context = useId();
  const uncertain = result?.kind === "uncertain";
  const retired = result?.kind === "conflict" || result?.kind === "blocked";
  const locked = !placed || pending || uncertain || retired;
  const choice = readChoice(kind, counted, alternate);
  const availability = repeatEdit(basis, choice);
  const invalid = typeof availability === "string" ? availability : null;
  const summary =
    choice === "off" || validRepeatSection(choice, basis.measureCount) ? passes(choice, basis.existing) : null;

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    input.current?.focus({ preventScroll: true });
    return () => {
      if (!element) return;
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || element.contains(focused);
      element.close();
      if (ownedFocus) restoreFocus(applied.current, element);
    };
  }, [restoreFocus]);

  function close() {
    if (!submitting.current && editor.finishRepeat(basis)) onClose();
  }

  async function submit(check: boolean) {
    if (submitting.current || retired || Boolean(uncertain) !== check) return;
    if (!check && (!placed || invalid)) return;
    submitting.current = true;
    setPending(true);
    if (!check) setResult(null);
    status.current?.focus({ preventScroll: true });
    try {
      const answer = await (check ? editor.checkRepeat(basis) : editor.applyRepeat(basis, choice, stillPlaced));
      if (answer.kind === "applied") {
        applied.current = true;
        if (editor.finishRepeat(basis)) onClose();
      } else {
        setResult(answer);
      }
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }

  function clearRefusal() {
    if (result?.kind === "refused") setResult(null);
  }

  return (
    <dialog
      className="song-information-dialog repeat-dialog"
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
        if (event.repeat && (event.key === "Enter" || (event.key === " " && event.target instanceof HTMLButtonElement)))
          event.preventDefault();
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
        <header className="bar-context-heading">
          <h2 id={heading}>Repeat section</h2>
          <p id={context}>
            Bar {basis.number} of {basis.measureCount} · All tracks and voices
          </p>
        </header>
        <label>
          Repeat type
          <select
            ref={input}
            value={kind}
            disabled={locked}
            onChange={(event) => {
              const next = event.currentTarget.value;
              if (next === "counted" || next === "alternate" || next === "off") setKind(next);
              clearRefusal();
            }}
          >
            <option value="counted">Counted repeat</option>
            <option value="alternate" disabled={basis.measureCount < 3}>
              First and second endings
            </option>
            {basis.existing && <option value="off">Clear repeat</option>}
          </select>
        </label>
        {basis.tool === "ending" && basis.measureCount < 3 && (
          <p>First and second endings need at least three written bars. You can apply a counted repeat here.</p>
        )}
        {kind === "counted" &&
          countedFields.map(([key, label]) => (
            <label key={key}>
              {label}
              <input
                type="number"
                min={key === "times" ? 2 : 1}
                max={key === "times" ? 255 : basis.measureCount}
                step={1}
                value={counted[key]}
                disabled={locked}
                onChange={(event) => {
                  setCounted({ ...counted, [key]: event.currentTarget.value });
                  clearRefusal();
                }}
              />
            </label>
          ))}
        {kind === "alternate" &&
          alternateFields.map(([key, label]) => (
            <label key={key}>
              {label}
              <input
                type="number"
                min={1}
                max={basis.measureCount}
                step={1}
                value={alternate[key]}
                disabled={locked}
                onChange={(event) => {
                  setAlternate({ ...alternate, [key]: event.currentTarget.value });
                  clearRefusal();
                }}
              />
            </label>
          ))}
        {summary && <p className="repeat-summary">{summary}</p>}
        <p
          className="song-information-status"
          ref={status}
          tabIndex={-1}
          role={result && !pending ? "alert" : "status"}
        >
          {pending
            ? "Checking edit result…"
            : (result?.message ?? (!placed ? "The selected bar is no longer ready for editing." : invalid))}
        </p>
        <div className="song-information-actions">
          <button type="button" onClick={close} disabled={pending || uncertain}>
            {retired ? "Close" : "Cancel"}
          </button>
          {uncertain ? (
            <button type="button" disabled={pending} onClick={() => void submit(true)}>
              Check edit result
            </button>
          ) : (
            !retired && (
              <button className="repeat-apply" type="submit" disabled={locked || invalid !== null}>
                Apply
              </button>
            )
          )}
        </div>
      </form>
    </dialog>
  );
}
