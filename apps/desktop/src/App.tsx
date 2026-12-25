import { createAlphaTabRenderer, type Renderer } from "@too-loud/notation-adapter";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { currentBar, currentStop, type Editor, type EditorState, isFretted } from "./editor/editor.ts";
import { isMac } from "./editor/keys.ts";
import { Score } from "./editor/Score.tsx";
import { describe } from "./editor/words.ts";
import { ImportScore } from "./ImportScore.tsx";
import { ProjectDialog, Projects, SongFeedback, Transport } from "./SongControls.tsx";
import type { ScoreChoice } from "./session/protocol.ts";
import { type BarDrawingGate, BarMenus, type MeasureContext } from "./workspace/BarMenus.tsx";
import { command, option, PaneToggles, Tool, usePanes } from "./workspace/Frame.tsx";
import { Icon } from "./workspace/Icons.tsx";
import { boundsOf } from "./workspace/MeasureSelection.tsx";
import { Palette } from "./workspace/Palette.tsx";
import { GlobalView, Inspector } from "./workspace/Panels.tsx";
import "./workspace/frame.css";

const SCORES = [
  { choice: "guitar", title: "Guitar, 8 empty bars", tab: "Guitar" },
  { choice: "longGuitar", title: "Guitar riff, 256 bars", tab: "Guitar riff" },
  { choice: "piano", title: "Piano", tab: "Piano" },
  { choice: "percussion", title: "Drums", tab: "Drums" },
  { choice: "clarinet", title: "Clarinet in B♭", tab: "Clarinet in B♭" },
] as const;

/** Sizes of the score in percent. 100 is easy to read from a normal distance. */
const SIZES = [60, 80, 100, 125, 160, 200];
const NORMAL_SIZE = 2;
const NORMAL_SCALE = 1.25;
const larger = (size: number) => Math.min(size + 1, SIZES.length - 1);
const smaller = (size: number) => Math.max(size - 1, 0);

/** Gives the keyboard back to the music. */
const focusScore = () => document.querySelector<HTMLElement>(".sheet")?.focus();

/** A click beside the controls takes nothing away from the score. */
function keepFocus(event: MouseEvent) {
  const { target } = event;
  if (!(target instanceof Element) || !target.closest(".bar, .document-strip, .editing-palette")) return;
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
  const [context, setContext] = useState<MeasureContext | null>(null);
  const drawingGate = useRef<BarDrawingGate | null>(null);
  const clearContext = useCallback(() => setContext(null), []);
  const panes = usePanes();

  const start = useCallback(() => {
    editor.open("guitar").catch((error: unknown) => setFailure(String(error)));
  }, [editor]);
  useEffect(start, [start]);
  useEffect(() => () => editor.stopPlayback(), [editor]);

  const percent = SIZES[size] ?? 100;

  // The size belongs to the window, so its keys work wherever the focus is.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.defaultPrevented ||
        event.isComposing ||
        !(isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey) ||
        event.altKey
      )
        return;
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

  const { palette, inspector, global, overlay } = panes.layout;
  return (
    <div
      className="window"
      data-palette={Boolean(state && palette && overlay !== "palette")}
      data-inspector={Boolean(state && inspector && overlay !== "inspector")}
      data-overview={Boolean(state && global)}
      data-overlay={state ? overlay : undefined}
    >
      <header className="bar">
        <div className="window-tools">
          <h1 className="brand">
            <Icon name="mark" />
            <span className="spoken">Too Loud</span>
          </h1>
          <BarMenus
            editor={editor}
            state={state}
            context={context}
            clearContext={clearContext}
            drawingGate={drawingGate}
          />
          <PaneToggles {...panes} />
          <fieldset className="tools size" aria-label="Size">
            <Tool label="Smaller" hint={`${command}−`} disabled={size === 0} onUse={() => setSize(smaller)}>
              <Icon name="minus" />
            </Tool>
            <output aria-label="Size of the score">{percent} %</output>
            <Tool
              label="Larger"
              hint={`${command}+`}
              disabled={size === SIZES.length - 1}
              onUse={() => setSize(larger)}
            >
              <Icon name="plus" />
            </Tool>
          </fieldset>
          <fieldset className="tools history" aria-label="History">
            <Tool
              label="Undo"
              hint={`${command}Z`}
              disabled={!state?.page.canUndo && !state?.typed && (!state?.problem || state.problem.kind === "refused")}
              onUse={() => void editor.perform({ do: "undo" })}
            >
              <Icon name="undo" />
            </Tool>
            <Tool
              label="Redo"
              hint={isMac ? "⇧⌘Z" : "Ctrl+Y"}
              disabled={!state?.page.canRedo}
              onUse={() => void editor.perform({ do: "redo" })}
            >
              <Icon name="redo" />
            </Tool>
          </fieldset>
        </div>
        <Transport editor={editor} state={state} />
      </header>
      <DocumentStrip editor={editor} state={state} />
      {state && palette && <Palette editor={editor} state={state} />}
      <main>
        {state && (
          <Score
            editor={editor}
            state={state}
            scale={(NORMAL_SCALE * percent) / 100}
            createRenderer={createRenderer}
            onMeasureContext={setContext}
            drawingGate={drawingGate}
          />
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
      {state && inspector && <Inspector editor={editor} state={state} focusScore={focusScore} />}
      {state && global && <GlobalView editor={editor} state={state} focusScore={focusScore} />}
      <footer className="bar">
        {state && <Position editor={editor} state={state} />}
        {state && <BarStatus state={state} />}
        {state && <Keys state={state} />}
      </footer>
      {state?.barDecision && !editor.project().prompt && <BarDecision editor={editor} decision={state.barDecision} />}
    </div>
  );
}

function BarStatus({ state }: { readonly state: EditorState }) {
  const bounds = state.range && boundsOf(state.range);
  const selection =
    bounds &&
    (bounds.first === bounds.last ? `Selected bar ${bounds.first}` : `Selected bars ${bounds.first}–${bounds.last}`);
  const text = [selection, state.barNotice].filter(Boolean).join(" · ");
  return (
    <output className="bar-status" title={text || undefined}>
      {text}
    </output>
  );
}

function BarDecision({
  editor,
  decision,
}: {
  readonly editor: Editor;
  readonly decision: NonNullable<EditorState["barDecision"]>;
}) {
  const [shown, setShown] = useState({ decision, generation: 0 });
  if (shown.decision !== decision) setShown({ decision, generation: shown.generation + 1 });
  const paste = decision.command === "paste";
  function resolve(accept: boolean) {
    void editor.resolveBars(accept, decision);
  }
  return (
    <ProjectDialog
      key={shown.generation}
      restoreFocus
      title={paste ? "Replace bar contents?" : "Delete selected bars?"}
      cancel={() => resolve(false)}
      actions={
        <button type="button" onClick={() => resolve(true)}>
          {paste ? "Replace contents" : "Delete bars"}
        </button>
      }
    >
      {decision.message}
    </ProjectDialog>
  );
}

function DocumentStrip({ editor, state }: { readonly editor: Editor; readonly state: EditorState | null }) {
  const byPointer = useRef(false);
  const project = state?.page.project;
  const title = project
    ? `Project ${project.id}`
    : state?.score === "imported"
      ? "Imported score"
      : (SCORES.find(({ choice }) => choice === state?.score)?.tab ?? "Opening score…");
  return (
    <section className="document-strip" aria-label="Score document">
      <div className="document-tab" aria-current="page" title={title}>
        <Icon name="document" />
        <span>{title}</span>
      </div>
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
          {SCORES.map(({ choice, title: option }) => (
            <option key={choice} value={choice}>
              {option}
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
          managed={Boolean(project)}
          focusScore={focusScore}
        />
      )}
      <Projects editor={editor} project={project} ready={state !== null} focusScore={focusScore} />
      <SongFeedback editor={editor} />
    </section>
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
