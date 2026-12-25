import { createAlphaTabRenderer, type NoteBase, type Renderer } from "@too-loud/notation-adapter";
import { type ReactNode, useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import {
  BASES,
  currentBar,
  currentStop,
  currentValue,
  type Editor,
  type EditorState,
  type Gesture,
  isFretted,
} from "./editor/editor.ts";
import { isMac } from "./editor/keys.ts";
import { Score } from "./editor/Score.tsx";
import { BASE_NAMES, describe } from "./editor/words.ts";
import { ImportScore } from "./ImportScore.tsx";
import { Projects, SongFeedback, Transport } from "./SongControls.tsx";
import type { ScoreChoice } from "./session/protocol.ts";

const SCORES: readonly { readonly choice: ScoreChoice; readonly title: string }[] = [
  { choice: "guitar", title: "Guitar, 8 empty bars" },
  { choice: "longGuitar", title: "Guitar riff, 256 bars" },
  { choice: "piano", title: "Piano" },
  { choice: "percussion", title: "Drums" },
  { choice: "clarinet", title: "Clarinet in B♭" },
];

/** Sizes of the score in percent. 100 is easy to read from a normal distance. */
const SIZES = [60, 80, 100, 125, 160, 200];
const NORMAL_SIZE = 2;
const NORMAL_SCALE = 1.25;
const larger = (size: number) => Math.min(size + 1, SIZES.length - 1);
const smaller = (size: number) => Math.max(size - 1, 0);

const command = isMac ? "⌘" : "Ctrl+";
const option = isMac ? "⌥" : "Alt+";

/** Gives the keyboard back to the music. */
const focusScore = () => document.querySelector<HTMLElement>(".sheet")?.focus();

/** A click beside the controls takes nothing away from the score. */
function keepFocus(event: MouseEvent) {
  const { target } = event;
  if (!(target instanceof Element) || !target.closest(".bar")) return;
  if (!target.closest("button, input, label, select")) event.preventDefault();
}

interface AppProps {
  readonly editor: Editor;
  /** Draws the score. A test may slow it down. */
  readonly createRenderer?: () => Renderer;
}

export function App({ editor, createRenderer = createAlphaTabRenderer }: AppProps) {
  const state = useSyncExternalStore(editor.subscribe, editor.state);
  const [size, setSize] = useState(NORMAL_SIZE);
  const [failure, setFailure] = useState<string | null>(null);
  const byPointer = useRef(false);

  const start = useCallback(() => {
    editor.open("guitar").catch((error: unknown) => setFailure(String(error)));
  }, [editor]);
  useEffect(start, [start]);
  useEffect(() => () => editor.stopPlayback(), [editor]);

  const perform = (gesture: Gesture) => () => void editor.perform(gesture);
  const percent = SIZES[size] ?? 100;

  // The size belongs to the window, so its keys work wherever the focus is.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(isMac ? event.metaKey : event.ctrlKey) || event.altKey) return;
      if (event.key === "+" || event.key === "=") setSize(larger);
      else if (event.key === "-") setSize(smaller);
      else if (event.key === "0") setSize(NORMAL_SIZE);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    window.addEventListener("mousedown", keepFocus);
    return () => window.removeEventListener("mousedown", keepFocus);
  }, []);

  const value = state && currentValue(state);
  return (
    <div className="window">
      <header className="bar">
        <h1>Too Loud</h1>
        <span className="select">
          <select
            aria-label="Open a score"
            value={state?.score ?? "guitar"}
            onPointerDown={() => (byPointer.current = true)}
            onKeyDown={() => (byPointer.current = false)}
            onChange={(event) => {
              // The list shows the new name once that score is there.
              void editor.open(event.target.value as ScoreChoice).catch(() => {});
              // Arrow keys walk through the list, so they keep the focus here.
              if (byPointer.current) focusScore();
            }}
          >
            {SCORES.map(({ choice, title }) => (
              <option key={choice} value={choice}>
                {title}
              </option>
            ))}
            {state?.score === "imported" && (
              <option value="imported" disabled>
                Imported score
              </option>
            )}
            {state?.score === "project" && (
              <option value="project" disabled>
                Project score
              </option>
            )}
          </select>
        </span>
        {editor.imports && (
          <ImportScore
            editor={editor}
            port={editor.imports}
            ready={state !== null}
            session={state?.page.score.session}
            revision={state?.page.score.revision}
            managed={Boolean(state?.page.project)}
            focusScore={focusScore}
          />
        )}
        <Transport editor={editor} ready={state !== null} />
        <Projects editor={editor} project={state?.page.project} ready={state !== null} focusScore={focusScore} />
        <div className="tools" role="toolbar" aria-label="Note length">
          {BASES.map((base) => (
            <Tool
              key={base}
              label={BASE_NAMES[base]}
              pressed={value?.base === base}
              onUse={perform({ do: "base", base })}
            >
              <NoteIcon base={base} />
            </Tool>
          ))}
          <Tool label="Dotted" hint="." pressed={(value?.dots ?? 0) > 0} onUse={perform({ do: "dot" })}>
            <NoteIcon base="quarter" dotted />
          </Tool>
          <Tool label="Rest" hint="R" onUse={perform({ do: "rest" })}>
            Rest
          </Tool>
        </div>
        <div className="tools" role="toolbar" aria-label="History">
          <Tool label="Undo" hint={`${command}Z`} disabled={!state?.page.canUndo} onUse={perform({ do: "undo" })}>
            Undo
          </Tool>
          <Tool
            label="Redo"
            hint={isMac ? "⇧⌘Z" : "Ctrl+Y"}
            disabled={!state?.page.canRedo}
            onUse={perform({ do: "redo" })}
          >
            Redo
          </Tool>
        </div>
        <div className="tools size" role="toolbar" aria-label="Size">
          <Tool label="Smaller" hint={`${command}−`} disabled={size === 0} onUse={() => setSize(smaller)}>
            −
          </Tool>
          <output aria-label="Size of the score">{percent} %</output>
          <Tool label="Larger" hint={`${command}+`} disabled={size === SIZES.length - 1} onUse={() => setSize(larger)}>
            +
          </Tool>
        </div>
        <SongFeedback editor={editor} />
      </header>
      <main>
        {state && (
          <Score editor={editor} state={state} scale={(NORMAL_SCALE * percent) / 100} createRenderer={createRenderer} />
        )}
        {failure && !state && (
          <p className="failure" role="alert">
            The Rust session did not answer. {failure}{" "}
            <button type="button" onClick={start}>
              Try again
            </button>
          </p>
        )}
      </main>
      <footer className="bar">
        {state && <Position editor={editor} state={state} />}
        {state && <Keys state={state} />}
      </footer>
    </div>
  );
}

/** Shows where the caret is. Another bar number moves it there. */
function Position({ editor, state }: { editor: Editor; state: EditorState }) {
  const { number } = currentStop(state);
  return (
    <form
      className="position"
      onSubmit={(event) => {
        event.preventDefault();
        const bar = Number(new FormData(event.currentTarget).get("bar")?.toString().trim() || Number.NaN);
        if (Number.isInteger(bar)) void editor.perform({ do: "goto", bar });
        focusScore();
      }}
    >
      <label>
        Bar{" "}
        <input
          key={`${state.page.score.session}:${number}`}
          name="bar"
          defaultValue={number}
          inputMode="numeric"
          size={3}
          autoComplete="off"
        />
      </label>{" "}
      of {state.page.score.measureCount}, {describe(state)}
    </form>
  );
}

interface ToolProps {
  readonly label: string;
  readonly hint?: string;
  readonly pressed?: boolean;
  readonly disabled?: boolean;
  readonly onUse: () => void;
  readonly children: ReactNode;
}

/** A button that leaves the keyboard with the score when the mouse uses it. */
function Tool({ label, hint, pressed, disabled, onUse, children }: ToolProps) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      title={hint ? `${label} (${hint})` : label}
      disabled={disabled}
      onPointerDown={(event) => event.preventDefault()}
      onClick={onUse}
    >
      {children}
    </button>
  );
}

/** The keys that matter where the caret is. */
function Keys({ state }: { state: EditorState }) {
  const keys: (readonly [key: string, use: string])[] = [];
  if (state.view === "tab") {
    keys.push(["0–9", "fret"], ["Enter", "end a one-digit fret"], ["← → ↑ ↓", "beat, string"]);
    keys.push([`${option}↑ ↓`, "same pitch, other string"], [`${command}↑`, "to the staff"]);
  } else if (currentBar(state).ladder.length > 0) {
    keys.push(["A–G", "write a pitch"], ["↑ ↓ Enter", "choose a pitch, write it"], ["Shift+Enter", "add to the chord"]);
    if (isFretted(state)) keys.push([`${command}↓`, "to the TAB"]);
    keys.push(["Shift+↑ ↓", "sharper, flatter"]);
  }
  keys.push(["R", "rest"], ["+ −", "longer, shorter"], ["Delete", "remove"]);
  return (
    <ul className="keys" aria-label="Keys">
      {keys.map(([key, use]) => (
        <li key={key}>
          <kbd>{key}</kbd> {use}
        </li>
      ))}
    </ul>
  );
}

const FLAGS: Partial<Record<NoteBase, number>> = { eighth: 1, sixteenth: 2, thirtySecond: 3 };

/** A plain note, drawn here so that the buttons need no font. */
function NoteIcon({ base, dotted = false }: { base: NoteBase; dotted?: boolean }) {
  const open = base === "whole" || base === "half";
  return (
    <svg viewBox="0 0 20 26" width="17" height="22" aria-hidden="true">
      <ellipse
        cx="8"
        cy="20"
        rx="4.7"
        ry="3.2"
        transform="rotate(-20 8 20)"
        fill={open ? "none" : "currentColor"}
        stroke="currentColor"
        strokeWidth="1.8"
      />
      {base !== "whole" && <path d="M12.6 18.6V2.5" stroke="currentColor" strokeWidth="1.7" />}
      {Array.from({ length: FLAGS[base] ?? 0 }, (_, flag) => (
        <path
          // biome-ignore lint/suspicious/noArrayIndexKey: the flags never change places
          key={flag}
          d={`M12.6 ${2.6 + flag * 4}c.4 3 4.8 3.4 4.2 7.6`}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.8"
        />
      ))}
      {dotted && <circle cx="17" cy="20" r="1.7" fill="currentColor" />}
    </svg>
  );
}
