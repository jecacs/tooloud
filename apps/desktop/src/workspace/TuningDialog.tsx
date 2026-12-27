import type { Pitch } from "@too-loud/notation-adapter";
import { type CSSProperties, useCallback, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { Editor, TuningDraft, TuningEditResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import {
  type AccidentalStyle,
  currentTuningPreset,
  ELECTRIC_HIGHEST_FRET,
  parseOpenPitch,
  presetTuning,
  respellOpenPitch,
  sameTuning,
  stepOpenPitch,
  tuningAccidentalStyle,
} from "../editor/tuning.ts";
import { pitchText } from "../editor/words.ts";
import { auditionTuning } from "../playback/tuning-audition.ts";
import type { RetuneDecision, RetunePolicy } from "../session/protocol.ts";
import { Icon } from "./Icons.tsx";
import "./song-information.css";
import "./tuning-dialog.css";

interface TuningOpener {
  readonly editor: Editor;
  readonly disabled: boolean;
  readonly strings: readonly { readonly open: Pitch }[];
  readonly onEdit: (button: HTMLButtonElement) => void;
}

function pitchSummary(strings: readonly { readonly open: Pitch }[]): string {
  return [...strings]
    .reverse()
    .map(({ open }) => pitchText(open))
    .join(" ");
}

function useTuningPreview(editor: Editor, allowed: boolean) {
  const [message, setMessage] = useState<string | null>(null);
  const stop = useRef<(() => void) | null>(null);
  const cancel = useCallback(() => {
    stop.current?.();
    stop.current = null;
  }, []);
  useLayoutEffect(() => {
    if (!allowed) cancel();
    return cancel;
  }, [allowed, cancel]);
  const reset = () => {
    cancel();
    setMessage(null);
  };
  const play = (pitches: readonly Pitch[]) => {
    reset();
    stop.current = auditionTuning(editor, pitches, setMessage);
  };
  return { play, reset, message };
}

export function ScoreTuningButton({ editor, disabled, strings, onEdit }: TuningOpener) {
  const available = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.tuningAvailable);
  const blocked = disabled || !available;
  return (
    <button
      type="button"
      className="score-heading-tuning"
      aria-label="Edit tuning from score"
      aria-disabled={blocked}
      onClick={(event) => {
        if (!blocked) onEdit(event.currentTarget);
      }}
    >
      Tuning {pitchSummary(strings)}
    </button>
  );
}

export function TrackTuning({
  editor,
  disabled,
  strings,
  onEdit,
  stillPainted,
}: TuningOpener & { readonly stillPainted: () => boolean }) {
  const available = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.tuningAvailable);
  const blocked = disabled || !available;
  const { play, reset, message } = useTuningPreview(editor, !blocked);

  return (
    <div className="track-tuning">
      <div className="track-tuning-controls">
        <button
          type="button"
          className="edit-tuning"
          aria-label="Edit tuning"
          aria-disabled={blocked}
          onClick={(event) => {
            if (blocked || !stillPainted()) return;
            reset();
            onEdit(event.currentTarget);
          }}
        >
          <span aria-hidden="true">⚙︎</span>
          <span>{pitchSummary(strings)}</span>
        </button>
        <button
          type="button"
          className="track-tuning-play"
          aria-label="Play tuning"
          aria-disabled={blocked}
          onClick={() => {
            if (!blocked && editor.tuningAvailable() && stillPainted())
              play([...strings].reverse().map(({ open }) => open));
          }}
        >
          <Icon name="play" />
        </button>
      </div>
      {message && <p role="alert">{message}</p>}
    </div>
  );
}

export function TuningDialog({
  editor,
  basis,
  stillPainted,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: TuningDraft;
  readonly stillPainted: () => boolean;
  readonly onClose: () => void;
  readonly restoreFocus: (outcome?: "capo-applied") => void;
}) {
  const isCapo = basis.mode === "capo";
  const [capoText, setCapoText] = useState(() => String(basis.capo));
  const [values, setValues] = useState<readonly string[]>(() => basis.tuning.map(pitchText));
  const [accidentalStyle, setAccidentalStyle] = useState(() => tuningAccidentalStyle(basis.tuning));
  const [detail, setDetail] = useState(true);
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<Exclude<TuningEditResult, { kind: "applied" }> | null>(null);
  const [rejectedPolicy, setRejectedPolicy] = useState<RetunePolicy | null>(null);
  const [drawingError, setDrawingError] = useState<string | null>(null);
  const [decisions, setDecisions] = useState<readonly RetuneDecision[]>([]);
  const [picked, setPicked] = useState<ReadonlyMap<string, number>>(() => new Map());
  const dialog = useRef<HTMLDialogElement>(null);
  const firstInput = useRef<HTMLInputElement>(null);
  const firstChoice = useRef<HTMLSelectElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const submittedPolicy = useRef<RetunePolicy | null>(null);
  const capoApplied = useRef(false);
  const submitting = useRef(false);
  const composing = useRef(false);
  const heading = useId();
  const neck = useId();
  const rows = useId();
  const feedback = useId();
  const retired = result?.kind === "conflict" || result?.kind === "blocked";
  const uncertain = result?.kind === "uncertain";
  const locked = pending || uncertain || retired;
  const available = useSyncExternalStore(editor.subscribeTextEditAvailability, () =>
    editor.tuningDraftAvailable(basis),
  );
  const {
    play,
    reset: cancelAudition,
    message: audioMessage,
  } = useTuningPreview(editor, !isCapo && available && !locked);
  const parsed = values.map(parseOpenPitch);
  const lowered = parsed.map((pitch) => pitch && stepOpenPitch(pitch, -1, accidentalStyle));
  const raised = parsed.map((pitch) => pitch && stepOpenPitch(pitch, 1, accidentalStyle));
  const lowerAll = lowered.every((pitch) => pitch !== undefined) ? lowered : null;
  const raiseAll = raised.every((pitch) => pitch !== undefined) ? raised : null;
  const tuning = parsed.every((pitch) => pitch !== undefined) ? parsed : null;
  const preset = currentTuningPreset(tuning);
  const tuningChanged = tuning !== null && !sameTuning(tuning, basis.tuning);
  const upgrade = !isCapo && basis.highestFret < ELECTRIC_HIGHEST_FRET && (basis.capo === 0 || tuningChanged);
  const value = Number(capoText);
  const capo = /^[0-9]+$/u.test(capoText) && value <= basis.highestFret ? value : null;
  const hasChanges = isCapo ? capo !== null && capo !== basis.capo : tuning !== null && (upgrade || tuningChanged);
  const canKeep = hasChanges && rejectedPolicy !== "frets";
  const canAdjust = hasChanges && rejectedPolicy !== "pitches" && decisions.every(({ note }) => picked.has(note));

  useLayoutEffect(() => {
    const element = dialog.current;
    if (isCapo && element) {
      const opener = element.closest(".window")?.querySelector<HTMLButtonElement>(".inspector button.edit-capo");
      // The application restores this opener only while its score authority is current.
      if (opener && element.ownerDocument.activeElement === opener) opener.blur();
    }
    element?.showModal();
    firstInput.current?.focus();
    return () => {
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || Boolean(element?.contains(focused));
      element?.close();
      if (ownedFocus) restoreFocus(capoApplied.current ? "capo-applied" : undefined);
    };
  }, [isCapo, restoreFocus]);

  useLayoutEffect(() => {
    if (decisions.length && dialog.current?.contains(document.activeElement)) firstChoice.current?.focus();
  }, [decisions]);

  function close() {
    if (!submitting.current && !uncertain && editor.finishTuning(basis)) {
      cancelAudition();
      onClose();
    }
  }

  function clearChoices() {
    editor.clearTuningChoices(basis);
    setDecisions([]);
    setPicked(new Map());
  }

  function resetProposal() {
    cancelAudition();
    clearChoices();
    setResult(null);
    setRejectedPolicy(null);
    setDrawingError(null);
  }

  function changeCapo(text: string) {
    if (locked || submitting.current || text === capoText) return;
    resetProposal();
    setCapoText(text);
  }

  function changeTuning(next: readonly string[], style?: AccidentalStyle) {
    if (locked || submitting.current) return;
    if (style) setAccidentalStyle(style);
    if (next.every((value, index) => values[index] === value)) return;
    resetProposal();
    setValues(next);
  }

  function changeString(index: number, value: string) {
    changeTuning(values.map((old, i) => (index === i ? value : old)));
  }

  function respell(style: AccidentalStyle) {
    changeTuning(
      values.map((value, index) => {
        const pitch = parsed[index];
        return (pitch && respellOpenPitch(pitch, style)) ?? value;
      }),
      style,
    );
  }

  function preview(pitches: readonly Pitch[]) {
    if (!locked && !submitting.current && editor.tuningDraftAvailable(basis) && stillPainted()) play(pitches);
  }

  async function submit(policy: RetunePolicy | null) {
    const check = policy === null;
    if (submitting.current || composing.current || retired || Boolean(uncertain) !== check) return;
    if (!check) {
      if (policy === "frets" ? !canKeep : !canAdjust) return;
      if (!stillPainted()) {
        setDrawingError(`Wait for the current score drawing before applying ${basis.mode}.`);
        return;
      }
    }
    cancelAudition();
    if (policy !== null) submittedPolicy.current = policy;
    if (policy === "frets") clearChoices();
    submitting.current = true;
    setPending(true);
    if (!check) setResult(null);
    setDrawingError(null);
    status.current?.focus();
    try {
      const choices =
        policy === "pitches"
          ? decisions.flatMap(({ note }) => {
              const string = picked.get(note);
              return string === undefined ? [] : [{ note, string }];
            })
          : [];
      const answer =
        policy === null
          ? await editor.checkTuning(basis)
          : isCapo
            ? capo !== null && (await editor.applyCapo(basis, capo, policy, choices))
            : tuning && (await editor.applyTuning(basis, tuning, policy, choices));
      if (!answer) return;
      if (answer.kind === "applied") {
        if (editor.finishTuning(basis)) {
          capoApplied.current = isCapo;
          onClose();
        }
      } else {
        setResult(answer);
        if (answer.kind === "refused") {
          const offered = answer.retuneChoices;
          setRejectedPolicy(offered ? null : submittedPolicy.current);
          if (offered) {
            setDecisions(offered);
            setPicked((previous) => {
              const next = new Map<string, number>();
              for (const { note, stops } of offered) {
                const selected = previous.get(note);
                if (selected !== undefined && stops.some(({ string }) => string === selected)) next.set(note, selected);
              }
              return next;
            });
          }
        } else if (answer.kind !== "uncertain") clearChoices();
      }
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }

  const validation = isCapo
    ? capo === null && `Enter a whole capo fret from 0 through ${basis.highestFret}.`
    : !tuning && "Enter sounding pitches from C-1 through G6, such as E2, F♯1 or B♭1.";
  const message = pending ? `Checking ${basis.mode}…` : (result?.message ?? drawingError ?? validation);

  return (
    <dialog
      className={`song-information-dialog tuning-dialog${isCapo ? " capo-dialog" : ""}`}
      ref={dialog}
      aria-labelledby={heading}
      aria-describedby={neck}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing || composing.current) return;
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
        if (!composing.current) close();
      }}
    >
      <form onSubmit={(event) => event.preventDefault()}>
        <div className="tuning-heading">
          <h2 id={heading}>{isCapo ? "Capo" : "Tuning"}</h2>
          <p id={neck} className="tuning-neck">
            {isCapo
              ? `Physical neck limit ${basis.highestFret}`
              : upgrade
                ? `Confirming extends this neck from ${basis.highestFret} to ${ELECTRIC_HIGHEST_FRET} frets.`
                : `${basis.highestFret} frets`}
          </p>
        </div>
        <div className="tuning-content">
          {isCapo ? (
            <div className="capo-settings">
              <p>Current capo {basis.capo}. Enter 0 to remove the capo.</p>
              <label>
                Capo fret
                <input
                  ref={firstInput}
                  type="text"
                  inputMode="numeric"
                  autoComplete="off"
                  spellCheck={false}
                  aria-invalid={capo === null}
                  aria-describedby={capo === null ? feedback : undefined}
                  disabled={locked}
                  value={capoText}
                  onChange={(event) => changeCapo(event.currentTarget.value)}
                />
              </label>
              <p>
                Highest relative fret{" "}
                <output aria-label="Highest relative fret">{capo === null ? "—" : basis.highestFret - capo}</output>
              </p>
              <p>Nut tuning, low to high</p>
              <p className="tuning-summary-pitches">{[...basis.tuning].reverse().map(pitchText).join(" ")}</p>
              <div className="capo-policies">
                <p>Keep the Fingering preserves the string and relative fret. The sounding pitches may change.</p>
                <p>Adjust the Fingering preserves the sounding pitches. You may need to choose a different string.</p>
              </div>
            </div>
          ) : (
            <>
              <div className="tuning-library">
                <span>Library</span>
                <span className="tuning-family">{values.length} strings</span>
                <span className="tuning-family">Guitar</span>
                <select
                  aria-label="Tuning preset"
                  disabled={locked}
                  value={preset}
                  onChange={(event) => {
                    const choice = event.currentTarget.value;
                    if (choice === "standard" || (choice === "dropD" && values.length === 6)) {
                      const next = presetTuning(values.length, choice);
                      changeTuning(next, tuningAccidentalStyle(next.map(parseOpenPitch)));
                    }
                  }}
                >
                  <option value="standard">Standard</option>
                  {values.length === 6 && <option value="dropD">Drop D</option>}
                  {preset === "custom" && <option value="custom">Custom</option>}
                </select>
              </div>
              <div className="tuning-summary">
                <span>Strings</span>
                <output className="tuning-summary-pitches" aria-label="Open string pitches">
                  {parsed
                    .map((pitch) => (pitch ? pitchText(pitch) : "—"))
                    .reverse()
                    .join(" ")}
                </output>
                <button type="button" aria-expanded={detail} aria-controls={rows} onClick={() => setDetail(!detail)}>
                  Detail <span aria-hidden="true">{detail ? "▴" : "▾"}</span>
                </button>
                <button
                  type="button"
                  className="tuning-play"
                  aria-label="Play tuning"
                  disabled={locked || !available || !tuning}
                  onClick={() => tuning && preview([...tuning].reverse())}
                >
                  <Icon name="play" />
                </button>
              </div>
              <fieldset
                id={rows}
                className="tuning-strings"
                aria-label="Sounding pitches"
                disabled={locked}
                hidden={!detail}
              >
                <div className="tuning-segments tuning-group-steps">
                  <button
                    type="button"
                    aria-label="Lower all strings"
                    title="Lower every string by one semitone"
                    disabled={!lowerAll}
                    onClick={() => lowerAll && changeTuning(lowerAll)}
                  />
                  <button
                    type="button"
                    aria-label="Raise all strings"
                    title="Raise every string by one semitone"
                    disabled={!raiseAll}
                    onClick={() => raiseAll && changeTuning(raiseAll)}
                  />
                </div>
                {values.map((value, index) => {
                  const string = index + 1;
                  const pitch = parsed[index];
                  const lower = lowered[index];
                  const raise = raised[index];
                  return (
                    <div className="tuning-string" key={string}>
                      <label htmlFor={`${heading}-string-${string}`}>{string}</label>
                      <input
                        ref={index === 0 ? firstInput : null}
                        id={`${heading}-string-${string}`}
                        aria-label={`String ${string} pitch`}
                        aria-invalid={!pitch}
                        aria-describedby={!pitch ? feedback : undefined}
                        type="text"
                        autoComplete="off"
                        spellCheck={false}
                        value={value}
                        onChange={(event) => changeString(index, event.currentTarget.value)}
                      />
                      <div className="tuning-steps">
                        <button
                          type="button"
                          aria-label={`Raise string ${string}`}
                          disabled={!raise}
                          onClick={() => raise && changeString(index, raise)}
                        >
                          ▴
                        </button>
                        <button
                          type="button"
                          aria-label={`Lower string ${string}`}
                          disabled={!lower}
                          onClick={() => lower && changeString(index, lower)}
                        >
                          ▾
                        </button>
                      </div>
                      <span
                        className="tuning-wire"
                        aria-hidden="true"
                        style={{ "--tuning-stroke": `${1 + index * 0.5}px` } as CSSProperties}
                      />
                      <button
                        type="button"
                        className="tuning-play"
                        aria-label={`Play string ${string}`}
                        disabled={!available || !pitch}
                        onClick={() => pitch && preview([pitch])}
                      >
                        <Icon name="play" />
                      </button>
                    </div>
                  );
                })}
              </fieldset>
              <div className="tuning-alteration">
                <span>Alteration</span>
                <div className="tuning-segments">
                  <button
                    type="button"
                    aria-label="Flats"
                    aria-pressed={accidentalStyle === "flats"}
                    disabled={locked}
                    onClick={() => respell("flats")}
                  >
                    ♭
                  </button>
                  <button
                    type="button"
                    aria-label="Sharps"
                    aria-pressed={accidentalStyle === "sharps"}
                    disabled={locked}
                    onClick={() => respell("sharps")}
                  >
                    ♯
                  </button>
                </div>
              </div>
            </>
          )}
          {decisions.length > 0 && (
            <fieldset className="tuning-decisions" disabled={locked}>
              <legend>Choose fingerings</legend>
              {decisions.map(({ note, bar, onset, string, pitch, stops }, index) => (
                <label key={note}>
                  <span
                    id={`${heading}-fingering-${index}`}
                  >{`Bar ${bar}, onset ${onset} quarters, string ${string}, ${pitchText(pitch)}`}</span>
                  <select
                    ref={index === 0 ? firstChoice : null}
                    aria-label={`Fingering ${index + 1}`}
                    aria-describedby={`${heading}-fingering-${index}`}
                    value={picked.get(note) ?? ""}
                    onChange={(event) => {
                      cancelAudition();
                      const next = new Map(picked);
                      const string = Number(event.currentTarget.value);
                      if (string) next.set(note, string);
                      else next.delete(note);
                      setPicked(next);
                      setResult(null);
                      setRejectedPolicy(null);
                      setDrawingError(null);
                    }}
                  >
                    <option value="">Choose a string</option>
                    {stops.map(({ string, fret }) => (
                      <option key={string} value={string}>
                        String {string}, fret {fret}
                      </option>
                    ))}
                  </select>
                </label>
              ))}
            </fieldset>
          )}
        </div>
        <p
          className="song-information-status"
          ref={status}
          id={feedback}
          tabIndex={-1}
          role={pending ? "status" : "alert"}
        >
          {[message, audioMessage].filter(Boolean).join(" ")}
        </p>
        <div className="song-information-actions">
          {!uncertain && !retired && (
            <button
              type="button"
              title="Keep the current frets. Sounding pitches may change."
              disabled={pending || !canKeep}
              onClick={() => void submit("frets")}
            >
              Keep the Fingering
            </button>
          )}
          <button type="button" onClick={close} disabled={pending || uncertain}>
            Cancel
          </button>
          {!uncertain && !retired && (
            <button
              type="button"
              className="tuning-primary"
              title="Keep the sounding pitches. Fingerings may change."
              disabled={pending || !canAdjust}
              onClick={() => void submit("pitches")}
            >
              Adjust the Fingering
            </button>
          )}
          {uncertain && (
            <button type="button" className="tuning-primary" onClick={() => void submit(null)} disabled={pending}>
              Check edit result
            </button>
          )}
        </div>
      </form>
    </dialog>
  );
}
