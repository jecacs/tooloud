import {
  BASES,
  currentBar,
  currentCell,
  currentStop,
  currentValue,
  type Editor,
  type EditorState,
  type Gesture,
  markedTechnique,
  pitchAtCaret,
  selectedNote,
  TECHNIQUES,
  type TechniqueKind,
  techniqueEdit,
} from "../editor/editor.ts";
import { BASE_NAMES } from "../editor/words.ts";
import { command, option, Tool } from "./Frame.tsx";
import { Icon, type IconName, NoteIcon } from "./Icons.tsx";

const techniqueKinds = Object.keys(TECHNIQUES) as TechniqueKind[];

const techniqueSymbols: Readonly<Partial<Record<TechniqueKind, string>>> = {
  dead: "×",
  staccato: "•",
  accent: ">",
  heavyAccent: "^",
  tenuto: "–",
};

interface Action {
  readonly label: string;
  readonly key: string;
  readonly icon: IconName;
  readonly gesture: Gesture;
  readonly enabled: boolean;
}

/** Buttons send the same gestures as the score's own keys. */
export function Palette({
  editor,
  state,
  techniqueReady = false,
  editingBlocked = false,
  onUse = (gesture) => void editor.perform(gesture),
}: {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly techniqueReady?: boolean;
  readonly editingBlocked?: boolean;
  readonly onUse?: (gesture: Gesture) => void;
}) {
  const perform = (gesture: Gesture) => () => {
    if (gesture.do === "delete" && (state.range || editor.state()?.range)) return;
    onUse(gesture);
  };
  const selectView = (view: EditorState["view"]) => () => {
    const active = editor.state();
    if (active && active.view !== view) onUse({ do: "view", view });
  };
  const value = currentValue(state);
  const duration = BASES.indexOf(value.base);
  const cell = currentCell(state);
  const note = selectedNote(state);
  const mark = markedTechnique(note);
  const instrument = state.page.score.parts.find(({ staves }) =>
    staves.some(({ staff }) => staff === state.page.staff),
  )?.instrument;
  const strings = instrument?.kind === "fretted" ? instrument.strings.length : 0;
  const pending = state.typed !== "";
  const string = pending ? state.string : note?.stop?.string;
  const canWrite = state.view === "staff" && pitchAtCaret(state, note) !== undefined;
  const { ladder } = currentBar(state);
  const { number } = currentStop(state);
  const tab = state.view === "tab";
  const choosing = state.problem?.kind === "choose";
  const question = state.problem !== null && state.problem.kind !== "refused";
  const chord = cell.kind === "notes" ? cell.notes : [];
  const drum = chord.findIndex(({ note }) => note === state.selected);
  const canGoUp = tab
    ? state.string > 1
    : ladder.length
      ? state.place < (ladder.at(-1)?.place ?? state.place)
      : drum > 0;
  const canGoDown = tab
    ? state.string < strings
    : ladder.length
      ? state.place > (ladder[0]?.place ?? state.place)
      : drum + 1 < chord.length;
  const before = number > 1;
  const after = number < state.page.score.measureCount;

  const edit: Action[] = [
    {
      label: "Confirm note",
      key: "Enter",
      icon: "confirm",
      gesture: { do: "confirm" },
      enabled: pending || canWrite || question,
    },
    {
      label: "Add chord tone",
      key: "Shift+Enter",
      icon: "chord",
      gesture: { do: "addTone" },
      enabled: canWrite && cell.kind === "notes",
    },
    {
      label: "Raise semitone",
      key: "Shift+↑",
      icon: "sharp",
      gesture: { do: "semitone", by: 1 },
      enabled: pending || Boolean(note?.written),
    },
    {
      label: "Lower semitone",
      key: "Shift+↓",
      icon: "flat",
      gesture: { do: "semitone", by: -1 },
      enabled: pending || Boolean(note?.written),
    },
    {
      label: tab ? "String above" : ladder.length ? "Higher staff position" : "Previous percussion note",
      key: "↑",
      icon: "up",
      gesture: { do: "line", by: 1 },
      enabled: choosing || canGoUp,
    },
    {
      label: tab ? "String below" : ladder.length ? "Lower staff position" : "Next percussion note",
      key: "↓",
      icon: "down",
      gesture: { do: "line", by: -1 },
      enabled: choosing || canGoDown,
    },
    {
      label: "Same pitch on string above",
      key: `${option}↑`,
      icon: "stringUp",
      gesture: { do: "string", by: -1 },
      enabled: string !== undefined && string > 1,
    },
    {
      label: "Same pitch on string below",
      key: `${option}↓`,
      icon: "stringDown",
      gesture: { do: "string", by: 1 },
      enabled: string !== undefined && string < strings,
    },
    {
      label: "Delete note or rest",
      key: "Delete",
      icon: "remove",
      gesture: { do: "delete" },
      enabled: !state.range && (pending || note !== null || cell.kind === "rest"),
    },
  ];
  const navigation: Action[] = [
    {
      label: "Previous beat",
      key: "←",
      icon: "previous",
      gesture: { do: "time", by: -1 },
      enabled: before || state.caret > 0,
    },
    {
      label: "Next beat",
      key: "→",
      icon: "next",
      gesture: { do: "time", by: 1 },
      enabled: after || state.caret < state.page.stops.length - 1,
    },
    {
      label: "Previous measure",
      key: `${command}←`,
      icon: "previousBar",
      gesture: { do: "bar", by: -1 },
      enabled: before,
    },
    { label: "Next measure", key: `${command}→`, icon: "nextBar", gesture: { do: "bar", by: 1 }, enabled: after },
  ];
  const tools = (actions: Action[]) =>
    actions.map(({ label, key, icon, gesture, enabled }) => (
      <Tool key={label} label={label} hint={key} disabled={!enabled} onUse={perform(gesture)}>
        <Icon name={icon} />
      </Tool>
    ));

  return (
    <aside className="editing-palette" aria-label="Editing palette">
      <div className="palette-section">
        <div className="palette-heading">
          <h2>Input</h2>
          <span>Voice {state.page.voice}</span>
        </div>
        <fieldset className="input-modes" aria-label="Input mode">
          <Tool label="Staff input" hint={`${command}↑`} pressed={state.view === "staff"} onUse={selectView("staff")}>
            <Icon name="staff" /> Staff
          </Tool>
          <Tool
            label="TAB input"
            hint={`${command}↓`}
            pressed={state.view === "tab"}
            disabled={strings === 0}
            onUse={selectView("tab")}
          >
            TAB
          </Tool>
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Rhythm</h2>
        <fieldset className="palette-grid" aria-label="Note length" disabled={editingBlocked}>
          {BASES.map((base) => (
            <Tool
              key={base}
              label={BASE_NAMES[base]}
              pressed={value.base === base}
              onUse={perform({ do: "base", base })}
            >
              <NoteIcon base={base} />
            </Tool>
          ))}
          <Tool label="Dotted" hint="." pressed={value.dots > 0} onUse={perform({ do: "dot" })}>
            <NoteIcon base="quarter" dotted />
          </Tool>
          <Tool label="Rest" hint="R" disabled={!pending && cell.kind === "rest"} onUse={perform({ do: "rest" })}>
            <Icon name="rest" />
          </Tool>
          <Tool label="Longer note length" hint="+" disabled={duration <= 0} onUse={perform({ do: "length", by: 1 })}>
            <Icon name="plus" />
          </Tool>
          <Tool
            label="Shorter note length"
            hint="−"
            disabled={duration < 0 || duration === BASES.length - 1}
            onUse={perform({ do: "length", by: -1 })}
          >
            <Icon name="minus" />
          </Tool>
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Notes</h2>
        <fieldset
          className="palette-grid"
          aria-label="Edit notes"
          disabled={editingBlocked}
          aria-describedby={mark ? "technique-help" : undefined}
        >
          {tools(edit)}
          <div className="palette-techniques">
            {techniqueKinds.map((kind) => {
              const gesture = techniqueEdit(state, kind);
              return (
                <Tool
                  key={kind}
                  label={TECHNIQUES[kind]}
                  pressed={mark === kind}
                  disabled={!techniqueReady || gesture === null}
                  onUse={() => {
                    if (gesture) perform(gesture)();
                  }}
                >
                  {techniqueSymbols[kind] && <span aria-hidden="true">{techniqueSymbols[kind]}</span>}
                  <span>{TECHNIQUES[kind]}</span>
                </Tool>
              );
            })}
            {mark && <p id="technique-help">Clear {TECHNIQUES[mark]} to switch techniques.</p>}
          </div>
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Move</h2>
        <fieldset className="palette-grid" aria-label="Move caret">
          {tools(navigation)}
        </fieldset>
      </div>
    </aside>
  );
}
