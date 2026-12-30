import { useId, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import type {
  SavedChanges,
  SavedEventFacts,
  SavedNoteFacts,
  SavedTransitionChanges,
  SavedVersionComparison,
} from "../session/protocol.ts";
import { bendText } from "./bend.ts";
import { TECHNIQUES } from "./editor.ts";
import { type RestoreSelection, type SavedVersions, savedVersionNumber } from "./saved-versions.ts";
import { TRANSITIONS } from "./transitions.ts";
import { TREMOLO_BAR_VIBRATO } from "./tremolo-bar.ts";
import { namePitch } from "./tuning.ts";
import { PICK_STROKES, pitchText, valueText } from "./words.ts";
import "./saved-versions.css";

type Facts = SavedNoteFacts | SavedEventFacts;

function describe(
  facts: Facts | null,
  {
    showTremoloBar,
    showBend,
    showPickStroke,
  }: {
    readonly showTremoloBar: boolean;
    readonly showBend: boolean;
    readonly showPickStroke: boolean;
  },
): readonly string[] {
  if (!facts) return ["Absent"];
  const lines = [
    `Bar ${facts.bar}, voice ${facts.voice}`,
    `${facts.onset === "0" ? "Start of bar" : `${facts.onset} quarter notes into bar`} · ${valueText(facts.value)}`,
  ];
  if ("noteCount" in facts) {
    lines.push(facts.noteCount === 0 ? "Rest" : `${facts.noteCount} ${facts.noteCount === 1 ? "note" : "notes"}`);
    if (facts.beatText) lines.push(`Beat text · ${facts.beatText}`);
    if (showPickStroke && facts.noteCount > 0) {
      lines.push(facts.pickStroke ? PICK_STROKES[facts.pickStroke] : "No pick stroke");
    }
    if (showTremoloBar && facts.noteCount > 0) {
      const { tremoloBarVibrato } = facts;
      lines.push(tremoloBarVibrato ? TREMOLO_BAR_VIBRATO[tremoloBarVibrato] : "No tremolo-bar vibrato");
    }
  } else {
    const { stop, written, writtenOverride, midi, bend, articulation, harmonic } = facts;
    if (stop) lines.push(`String ${stop.string}, fret ${stop.fret}`);
    if (written) lines.push(`Written ${pitchText(written)}`);
    if (writtenOverride) lines.push(`Written override ${pitchText(writtenOverride)}`);
    if (midi !== null) lines.push(`${harmonic ? "Stopped MIDI" : "MIDI"} ${midi}`);
    if (articulation) lines.push(TECHNIQUES[articulation]);
    if (harmonic) {
      lines.push(
        `Preview pitch ${namePitch(harmonic.key, "sharps")} (MIDI ${harmonic.key})`,
        `Touch fret ${harmonic.touch}`,
      );
    }
    if (showBend) lines.push(bend ? `Bend ${bendText(bend)}` : "No bend");
  }
  return lines;
}

function ChangeTable<T extends Facts>({ name, changes }: { readonly name: string; readonly changes: SavedChanges<T> }) {
  return (
    <div className="saved-versions-group">
      <div className="saved-versions-summary">
        <h4>{name}</h4>
        <p>
          {changes.added} added · {changes.removed} removed · {changes.changed} changed
        </p>
      </div>
      {changes.omitted > 0 && (
        <p>
          {changes.omitted} {changes.omitted === 1 ? "row omitted" : "rows omitted"}
        </p>
      )}
      {changes.sample.length > 0 && (
        <table aria-label={`${name} detail`}>
          <thead>
            <tr>
              <th scope="col">Change</th>
              <th scope="col">Before</th>
              <th scope="col">After</th>
            </tr>
          </thead>
          <tbody>
            {changes.sample.map(({ id, before, after }) => {
              const showTremoloBar = Boolean(
                (before && "tremoloBarVibrato" in before && before.tremoloBarVibrato) ||
                  (after && "tremoloBarVibrato" in after && after.tremoloBarVibrato),
              );
              const showBend = Boolean(
                (before && "bend" in before && before.bend) || (after && "bend" in after && after.bend),
              );
              const showPickStroke = Boolean(
                (before && "pickStroke" in before && before.pickStroke) ||
                  (after && "pickStroke" in after && after.pickStroke),
              );
              const details = { showTremoloBar, showBend, showPickStroke };
              const earlier = describe(before, details);
              const later = describe(after, details);
              const sameDetails =
                earlier.length === later.length && earlier.every((fact, index) => fact === later[index]);
              return (
                <tr key={id}>
                  <th scope="row">
                    {before === null ? "Added" : after === null ? "Removed" : "Changed"}
                    {sameDetails && <small>Outside the displayed detail</small>}
                  </th>
                  <td>
                    {earlier.map((fact) => (
                      <span key={fact}>{fact}</span>
                    ))}
                  </td>
                  <td>
                    {later.map((fact) => (
                      <span key={fact}>{fact}</span>
                    ))}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </div>
  );
}

function TransitionChanges({ changes }: { readonly changes: SavedTransitionChanges }) {
  return (
    <div className="saved-versions-group">
      <div className="saved-versions-summary">
        <h4>Transitions</h4>
        <p>
          {changes.added} added · {changes.removed} removed · {changes.changed} changed
        </p>
      </div>
      {changes.omitted > 0 && (
        <p>
          {changes.omitted} {changes.omitted === 1 ? "row omitted" : "rows omitted"}
        </p>
      )}
      <table aria-label="Transitions detail">
        <thead>
          <tr>
            <th scope="col">Change</th>
            <th scope="col">Before</th>
            <th scope="col">After</th>
          </tr>
        </thead>
        <tbody>
          {changes.sample.map(({ from, to, before, after }) => (
            <tr key={from + to}>
              <th scope="row" title={`Note ${from} to note ${to}`}>
                {before === null ? "Added" : after === null ? "Removed" : "Changed"}
              </th>
              <td>{before === null ? "Absent" : TRANSITIONS[before]}</td>
              <td>{after === null ? "Absent" : TRANSITIONS[after]}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Comparison({ result }: { readonly result: SavedVersionComparison }) {
  const areas = [
    result.scoreChanged && "Score",
    result.timelineChanged && "Timeline",
    result.mediaChanged && "Media",
    result.songMetadataChanged && "Song information",
  ].filter(Boolean);
  return (
    <div className="saved-versions-result">
      <div className="saved-versions-summary">
        <h3>Comparison</h3>
        <p role="status">
          {result.unchanged
            ? "No differences between these Saves."
            : areas.length
              ? `Affected areas · ${areas.join(", ")}`
              : "Ordinary notes or events changed."}
        </p>
      </div>
      {!result.unchanged && !result.notes.sample.length && !result.events.sample.length && !result.transitions && (
        <p>This change has no ordinary note or event rows.</p>
      )}
      <ChangeTable name="Notes" changes={result.notes} />
      <ChangeTable name="Events" changes={result.events} />
      {result.transitions && <TransitionChanges changes={result.transitions} />}
    </div>
  );
}

const noSubscription = () => () => {};
const noState = () => null;
const saveLabel = (number: number, latest: boolean) => `Save ${number}${latest ? " · Latest" : ""}`;

interface SavedVersionsPanelProps {
  readonly id: string;
  /** The live view for the current custody, or null while its authority is unsettled. */
  readonly history: SavedVersions | null;
  readonly dirty: boolean;
  readonly onDismiss: () => void;
  readonly restore?: {
    readonly available: boolean;
    readonly open: (selection: RestoreSelection, opener: HTMLButtonElement) => void;
  };
}

export function SavedVersionsPanel({ id, history, dirty, onDismiss, restore }: SavedVersionsPanelProps) {
  const title = useId();
  const heading = useRef<HTMLHeadingElement>(null);
  const entered = useRef(false);
  const state = useSyncExternalStore(history?.subscribe ?? noSubscription, history?.state ?? noState);
  const source = restore && history?.restoreSelection();

  useLayoutEffect(() => {
    if (!history?.current()) return;
    if (!entered.current) {
      entered.current = true;
      heading.current?.focus({ preventScroll: true });
    }
    void history.refresh();
    return () => history.cancel();
  }, [history]);

  function dismiss() {
    history?.cancel();
    onDismiss();
  }

  return (
    <section
      id={id}
      className="saved-versions"
      aria-labelledby={title}
      onKeyDown={(event) => {
        if (event.key === "Escape" && !event.nativeEvent.isComposing) {
          event.preventDefault();
          event.stopPropagation();
          dismiss();
        }
      }}
    >
      <div className="saved-versions-heading">
        <h3 id={title} ref={heading} tabIndex={-1}>
          Saved versions
        </h3>
        <button type="button" onClick={dismiss} aria-label="Close saved versions">
          ×
        </button>
      </div>
      {dirty && <p>Showing saved content. The current score has unsaved edits.</p>}
      {state?.error && (
        <div className="saved-versions-error">
          <p role="alert">{state.error}</p>
          <button
            type="button"
            onClick={() => {
              if (!history?.current()) return;
              heading.current?.focus({ preventScroll: true });
              void history.refresh();
            }}
          >
            Refresh Saves
          </button>
        </div>
      )}
      {!state && <p role="status">Saved versions are temporarily unavailable.</p>}
      {state?.loading === "page" && <p role="status">Loading Saves…</p>}
      {state?.loading === "comparison" && <p role="status">Comparing Saves…</p>}
      {state?.page &&
        (state.page.versions.length === 0 ? (
          <p role="status">No explicit Saves yet.</p>
        ) : (
          <>
            {(state.pageNumber > 1 || state.page.nextCursor) && (
              <div className="saved-versions-navigation">
                <button
                  type="button"
                  aria-disabled={state.pageNumber === 1 || state.loading === "page"}
                  onClick={() => void history?.navigate(-1)}
                >
                  Earlier Saves
                </button>
                <span>Page {state.pageNumber}</span>
                <button
                  type="button"
                  aria-disabled={!state.page.nextCursor || state.loading === "page"}
                  onClick={() => void history?.navigate(1)}
                >
                  Later Saves
                </button>
              </div>
            )}
            {state.pageNumber === 1 && state.page.versions.length === 1 && <p>One explicit Save.</p>}
            <div className="saved-versions-selection">
              {(["before", "after"] as const).map((side) => {
                const picked = state[side];
                const chosenElsewhere = picked && !state.page?.versions.includes(picked.id);
                return (
                  <label key={side}>
                    {side === "before" ? "Before" : "After"}
                    <select
                      value={picked?.id ?? ""}
                      disabled={state.loading === "page"}
                      onChange={(event) => history?.select(side, event.target.value)}
                    >
                      <option value="">Choose a Save</option>
                      {chosenElsewhere && (
                        <option value={picked.id}>{saveLabel(picked.number, picked.id === state.page?.head)}</option>
                      )}
                      {state.page?.versions.map((id, index) => (
                        <option key={id} value={id}>
                          {saveLabel(savedVersionNumber(state.pageNumber, index), id === state.page?.head)}
                        </option>
                      ))}
                    </select>
                  </label>
                );
              })}
              <button
                type="button"
                aria-disabled={!state.before || !state.after || state.loading !== null}
                onClick={() => void history?.compare()}
              >
                Compare Saves
              </button>
            </div>
            {restore && source && (
              <div className="saved-versions-restore">
                <button
                  type="button"
                  disabled={!restore.available}
                  onClick={(event) => {
                    if (restore.available) restore.open(source, event.currentTarget);
                  }}
                >
                  Restore Save {source.source.number}…
                </button>
              </div>
            )}
          </>
        ))}
      {state?.comparison && <Comparison result={state.comparison} />}
    </section>
  );
}
