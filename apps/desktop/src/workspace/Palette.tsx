import { type FrettedVibrato, type NoteBase, TRANSITION_KINDS, type TransitionKind } from "@too-loud/notation-adapter";
import { type ReactNode, useSyncExternalStore } from "react";
import { selectedBeats } from "../editor/beat-selection.ts";
import {
  BASES,
  type BarContextKind,
  barContextEligible,
  currentBar,
  currentCell,
  currentStop,
  currentValue,
  type Editor,
  type EditorState,
  type Gesture,
  incomingTieGesture,
  isLocalFrettedTechnique,
  isPassageTechnique,
  isTriplet,
  markedTechnique,
  pitchAtCaret,
  type RepeatTool,
  SHEET_WRITES,
  selectedNote,
  TECHNIQUES,
  type TechniqueKind,
  techniqueEdit,
  tieGesture,
  transitionGesture,
  tremoloBarVibratoGesture,
  VIBRATO,
  vibratoGesture,
  voiceNumbers,
} from "../editor/editor.ts";
import { TECHNIQUE_SHORTCUTS } from "../editor/keys.ts";
import { TRANSITIONS } from "../editor/transitions.ts";
import { TREMOLO_BAR_VIBRATO } from "../editor/tremolo-bar.ts";
import { BASE_NAMES, valueText } from "../editor/words.ts";
import type { PassageTechnique } from "../session/protocol.ts";
import { BAR_CONTEXT_LABELS } from "./bar-context-values.ts";
import { DynamicTools } from "./DynamicTools.tsx";
import { command, option, Tool } from "./Frame.tsx";
import { Icon, type IconName, NoteIcon } from "./Icons.tsx";
import { PaletteGlyph, type PaletteGlyphName } from "./PaletteIcons.tsx";
import { ignoreRepeatedActivation } from "./TrackButtons.tsx";

const techniqueKinds = Object.keys(TECHNIQUES) as TechniqueKind[];
const passageTechniqueKinds = techniqueKinds.filter(isPassageTechnique);
const localTechniqueKinds = techniqueKinds.filter(isLocalFrettedTechnique);
const vibratoGlyphs = { slight: "slightVibrato", wide: "wideVibrato" } as const;
const tremoloBarGlyphs = { slight: "slightTremoloBarVibrato", wide: "wideTremoloBarVibrato" } as const;
const transitionGlyphs = {
  shiftSlide: "slide",
  legatoSlide: "legatoSlide",
  hammerOn: "hammerOn",
  pullOff: "pullOff",
} as const satisfies Record<TransitionKind, PaletteGlyphName>;
const vibratoStrengths = Object.keys(VIBRATO) as FrettedVibrato[];
const techniqueGlyphs = {
  dead: "dead",
  staccato: "staccato",
  accent: "accent",
  heavyAccent: "heavyAccent",
  tenuto: "tenuto",
  ghost: "ghost",
  naturalHarmonic: "harmonic",
  artificialHarmonic: "artificialHarmonic",
  tremoloEighth: "tremoloEighth",
  tremoloSixteenth: "tremoloSixteenth",
  tremoloThirtySecond: "tremoloThirtySecond",
} as const satisfies Record<Exclude<TechniqueKind, "setLetRing" | "setPalmMute">, PaletteGlyphName>;

type PlannedTool = readonly [label: string, glyph: PaletteGlyphName];

const measureTools: readonly PlannedTool[] = [
  ["Swing feel", "swing"],
  ["Bar line", "barline"],
  ["Double bar line", "doubleBarline"],
];

const repeatTools = [
  ["Repeat start", "repeatStart"],
  ["Repeat end", "repeatEnd"],
  ["Alternate ending", "ending"],
] as const satisfies readonly (readonly [string, RepeatTool])[];

const barContextKinds = ["clef", "key", "meter"] as const;

const rhythmTools: readonly PlannedTool[] = [
  ["Natural", "natural"],
  ["Fermata", "fermata"],
];

const notationTools: readonly PlannedTool[] = [
  ["Timer", "clock"],
  ["Stem up", "stemUp"],
  ["Stem down", "stemDown"],
  ["Beam grouping", "beams"],
];

const automationTools: readonly PlannedTool[] = [
  ["Tempo automation", "tempo"],
  ["Master level automation", "masterLevel"],
  ["Master pan automation", "masterPan"],
  ["Track level automation", "trackLevel"],
  ["Track pan automation", "trackPan"],
];

function unavailable(label: string, reason: string, art: ReactNode, className?: string) {
  return (
    <button
      key={label}
      className={className}
      type="button"
      disabled
      aria-label={label}
      aria-description={reason}
      title={`${label} · ${reason}`}
    >
      {art}
    </button>
  );
}

function planned(tools: readonly PlannedTool[], reason: string) {
  return tools.map(([label, glyph]) => unavailable(label, reason, <PaletteGlyph name={glyph} />));
}

function SectionMarkerTool({ editor, onEdit }: { readonly editor: Editor; readonly onEdit: (() => void) | undefined }) {
  // Queue availability can change between published score states. Only this button needs that update.
  const available = useSyncExternalStore(editor.subscribeTextEditAvailability, editor.sectionAvailable);
  return (
    <Tool
      label="Section marker"
      disabled={!available || !onEdit}
      disabledReason="Finish the current action and place the caret in a bar"
      onUse={() => onEdit?.()}
    >
      <PaletteGlyph name="section" />
    </Tool>
  );
}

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
  localTechniqueReady = false,
  tieReady = false,
  transitionReady = false,
  dynamicAttackReady = false,
  dynamicBarReady = false,
  editingBlocked = false,
  beatBlocked = editor.beatCommandsBlocked(),
  passageReady = !editingBlocked,
  onPassage,
  onEditSection,
  onEditBend,
  onEditBarContext,
  onEditRepeat,
  voiceReady = false,
  addVoiceReady = false,
  canAddVoice = false,
  onVoice,
  onUse = (gesture) => void editor.perform(gesture),
}: {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly techniqueReady?: boolean;
  readonly localTechniqueReady?: boolean;
  readonly tieReady?: boolean;
  readonly transitionReady?: boolean;
  readonly dynamicAttackReady?: boolean;
  readonly dynamicBarReady?: boolean;
  readonly editingBlocked?: boolean;
  readonly beatBlocked?: boolean;
  readonly passageReady?: boolean;
  readonly onPassage?: (technique: PassageTechnique) => void;
  readonly onEditSection?: () => void;
  readonly onEditBend?: () => void;
  readonly onEditBarContext?: (kind: BarContextKind) => void;
  readonly onEditRepeat?: (tool: RepeatTool) => void;
  readonly voiceReady?: boolean;
  readonly addVoiceReady?: boolean;
  readonly canAddVoice?: boolean;
  readonly onVoice?: (voice: number, button: HTMLButtonElement) => void;
  readonly onUse?: (gesture: Gesture, keyboardButton?: HTMLButtonElement) => void;
}) {
  const perform = (gesture: Gesture, keyboardButton?: HTMLButtonElement) => () => {
    if (editor.beatCommandsBlocked() && SHEET_WRITES.has(gesture.do)) return;
    if (gesture.do === "delete" && (state.range || editor.state()?.range)) return;
    if (keyboardButton) onUse(gesture, keyboardButton);
    else onUse(gesture);
  };
  const selectView = (view: EditorState["view"]) => () => {
    const active = editor.state();
    if (active && active.view !== view) onUse({ do: "view", view });
  };
  const tie = tieGesture(state);
  const incomingTie = incomingTieGesture(state);
  const tieUnavailable = (gesture: Gesture | null, noTarget: string) =>
    beatBlocked
      ? "Tie editing is unavailable for selected beats"
      : state.page.score.tieEditingUnavailable
        ? "Tie editing is unavailable in this score"
        : state.typed
          ? "Finish or cancel the pending fret"
          : state.range
            ? "Clear the bar selection to edit one tie"
            : gesture
              ? "Wait for the selected tone to be ready"
              : noTarget;
  const voices = voiceNumbers(state);
  const value = currentValue(state);
  const duration = BASES.indexOf(value.base);
  const triplet = isTriplet(value);
  const rhythmAvailability = (reason?: string) => {
    const disabledReason = beatBlocked
      ? "Editing is unavailable for selected beats"
      : editingBlocked
        ? "The score position is unavailable for editing"
        : reason;
    return disabledReason ? { disabled: true, disabledReason } : { disabled: false };
  };
  const cell = currentCell(state);
  const note = selectedNote(state);
  const passage = state.range?.kind === "beats" ? state.range : null;
  const passageTones = passage
    ? selectedBeats(state.page, passage).flatMap(({ cell }) =>
        cell.kind === "notes" ? cell.notes.filter(({ stop }) => stop) : [],
      )
    : [];
  const passageMarks = passageTones.map(markedTechnique);
  const passageHasVibrato = passageTones.some(({ vibrato }) => vibrato !== undefined);
  const passageHasBend = passageTones.some(({ bend }) => bend !== undefined);
  const passageHasLocalTechnique = passageMarks.some((kind) => kind !== null && isLocalFrettedTechnique(kind));
  const existingMarks = new Set(passageMarks.filter((kind) => kind !== null));
  const mark = passage
    ? existingMarks.size === 1
      ? existingMarks.values().next().value
      : null
    : markedTechnique(note);
  const conflictHelp =
    passageHasBend || (!passage && note?.bend)
      ? "Open Bend on the selected tone to clear its curve before applying another playing technique."
      : passageHasVibrato
        ? "Select individual tones to change vibrato."
        : passageHasLocalTechnique
          ? "Select individual tones to change these playing techniques."
          : existingMarks.size > 1
            ? "Select beats with the same playing technique to clear their marks."
            : mark
              ? `Clear ${TECHNIQUES[mark]} to switch techniques.`
              : !passage && note?.vibrato
                ? `Clear ${VIBRATO[note.vibrato]} before applying another playing technique.`
                : null;
  const renderTechnique = (kind: TechniqueKind) => {
    const local = isLocalFrettedTechnique(kind);
    const gesture = passage ? null : techniqueEdit(state, kind);
    const hint = kind === "setPalmMute" && !passage ? undefined : TECHNIQUE_SHORTCUTS[kind];
    const namedMark = kind === "setLetRing" || kind === "setPalmMute";
    const pressed = passage
      ? !local && passageMarks.length > 0 && passageMarks.every((mark) => mark === kind)
      : (!local || !state.range) && mark === kind;
    const conflicts = existingMarks.size > 1 || (existingMarks.size === 1 && !existingMarks.has(kind));
    const disabled = passage
      ? !isPassageTechnique(kind) ||
        passageHasVibrato ||
        passageHasBend ||
        conflicts ||
        !passageReady ||
        !editor.canPassage(kind)
      : beatBlocked || !(local ? localTechniqueReady : techniqueReady) || gesture === null;
    let disabledReason: string | undefined;
    if (local && disabled) {
      if (state.range) disabledReason = "Select one tone to edit this technique";
      else if (state.typed) disabledReason = "Finish or cancel the pending fret";
      else if (conflictHelp && !pressed) disabledReason = conflictHelp;
      else if (note?.tieFrom || note?.tieTo || note?.tieEndpoint) disabledReason = "Clear the tie first";
      else if (note?.transitionFrom || note?.transitionTo) disabledReason = "Clear the transition first";
      else if (cell.kind === "notes" && cell.tremoloBarVibrato)
        disabledReason = `Clear ${TREMOLO_BAR_VIBRATO[cell.tremoloBarVibrato]} first`;
      else if (!localTechniqueReady) disabledReason = "Select a playable tone visible in the score";
      else if (kind === "naturalHarmonic") disabledReason = "Select an eligible natural harmonic touch";
      else if (kind === "artificialHarmonic")
        disabledReason = "Select an eligible stopped fret with room for an octave touch";
      else if (kind === "ghost") disabledReason = "Select an ordinary fretted note";
      else disabledReason = "Select a note long enough for at least two picks";
    }
    return (
      <Tool
        key={kind}
        label={TECHNIQUES[kind]}
        pressed={pressed}
        disabled={disabled}
        {...(disabledReason && { disabledReason })}
        {...(hint && { hint })}
        {...(namedMark && { className: "palette-wide-symbol" })}
        {...(local && { onKeyDown: ignoreRepeatedActivation })}
        onUse={(event) => {
          if (disabled) return;
          if (passage && isPassageTechnique(kind)) onPassage?.(kind);
          else if (gesture) {
            const button = event?.currentTarget;
            const keyboard = local && event?.detail === 0 && button?.ownerDocument.activeElement === button;
            perform(gesture, keyboard ? button : undefined)();
          }
        }}
      >
        {namedMark ? (
          <span className="palette-type">{kind === "setLetRing" ? "Let ring" : "P.M."}</span>
        ) : (
          <PaletteGlyph name={techniqueGlyphs[kind]} />
        )}
      </Tool>
    );
  };
  const instrument = state.page.score.parts.find(({ staves }) =>
    staves.some(({ staff }) => staff === state.page.staff),
  )?.instrument;
  const strings = instrument?.kind === "fretted" ? instrument.strings.length : 0;
  const pending = state.typed !== "";
  const repeatBlocked =
    state.page.score.nonlinearForm === "other"
      ? "This score uses a performance order the repeat editor cannot change"
      : !state.page.score.repeatEditing
        ? "Repeat editing needs full measured bars at a steady tempo in a supported pitched or guitar score without audio tracks, percussion or grace notes"
        : state.range
          ? "Place the caret in one bar to edit a repeat section"
          : pending
            ? "Finish or cancel the pending fret"
            : "Finish the current action and place the caret in a visible bar";
  const string = pending ? state.string : note?.stop?.string;
  const canWrite = state.view === "staff" && pitchAtCaret(state, note) !== undefined;
  const bar = currentBar(state);
  const { ladder } = bar;
  const { number } = currentStop(state);
  const head = state.page.score.measures.find(({ measure }) => measure === bar.measure);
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
  const tools = (actions: Action[], blocked = false) =>
    actions.map(({ label, key, icon, gesture, enabled }) => (
      <Tool key={label} label={label} hint={key} disabled={blocked || !enabled} onUse={perform(gesture)}>
        <Icon name={icon} />
      </Tool>
    ));

  const baseTool = (base: NoteBase) => (
    <Tool
      key={base}
      label={BASE_NAMES[base]}
      pressed={value.base === base}
      {...rhythmAvailability()}
      onUse={perform({ do: "base", base })}
    >
      <NoteIcon base={base} />
    </Tool>
  );

  return (
    <aside className="editing-palette palette-content" aria-label="Editing palette">
      <div className="palette-section">
        <h2>Input</h2>
        <div className="palette-voice-strip">
          <fieldset className="palette-voice-strip" aria-label="Voices">
            {[1, 2, 3, 4].map((voice) => {
              const current = voice === state.page.voice;
              const exists = voices.includes(voice);
              const creates = !exists && voice > 1 && canAddVoice;
              const description = current
                ? "Current editing voice"
                : creates
                  ? "Create an empty voice and make it active"
                  : exists
                    ? "Switch to this editing voice"
                    : "This voice is unavailable";
              return (
                <button
                  key={voice}
                  type="button"
                  aria-label={`Voice ${voice}`}
                  data-voice={voice}
                  aria-current={current || undefined}
                  aria-description={description}
                  title={`Voice ${voice} · ${description}`}
                  disabled={current || !(exists ? voiceReady : creates && addVoiceReady)}
                  onKeyDown={ignoreRepeatedActivation}
                  onClick={(event) => onVoice?.(voice, event.currentTarget)}
                >
                  {voice}
                  {creates && (
                    <span className="voice-create" aria-hidden="true">
                      +
                    </span>
                  )}
                </button>
              );
            })}
          </fieldset>
          <div className="palette-voice-strip">
            {unavailable("Multiple voices", "Editing across voices is unavailable", <PaletteGlyph name="voices" />)}
            {unavailable("Layout editing", "Measure spacing edits are unavailable", <PaletteGlyph name="layout" />)}
          </div>
        </div>
        <div className="palette-wide-actions">
          {unavailable(
            "Lyrics",
            "Lyric placement is unavailable",
            <>
              <PaletteGlyph name="lyrics" />
              <span>Lyrics</span>
            </>,
          )}
          {unavailable(
            "Chords",
            "Chord symbols are unavailable",
            <>
              <PaletteGlyph name="diagram" />
              <span>Chords</span>
            </>,
          )}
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
        <h2>Measures</h2>
        <fieldset className="palette-grid" aria-label="Measure notation">
          {barContextKinds.map((kind) => {
            const eligible = head && barContextEligible(bar, head, kind);
            return (
              <Tool
                key={kind}
                label={BAR_CONTEXT_LABELS[kind]}
                disabled={!onEditBarContext || !eligible}
                disabledReason={
                  eligible
                    ? "Finish the current action and place the caret in a visible bar"
                    : "This change is unavailable in the current bar"
                }
                onUse={() => onEditBarContext?.(kind)}
              >
                <PaletteGlyph name={kind} />
              </Tool>
            );
          })}
          {planned(measureTools, "Measure notation edits are unavailable")}
          {repeatTools.map(([label, tool]) => (
            <Tool
              key={tool}
              label={label}
              disabled={!onEditRepeat}
              disabledReason={repeatBlocked}
              onUse={() => onEditRepeat?.(tool)}
            >
              <PaletteGlyph name={tool} />
            </Tool>
          ))}
          {unavailable("Coda", "Measure notation edits are unavailable", <PaletteGlyph name="coda" />)}
          {unavailable("Ottava alta", "Octave signs are unavailable", <span className="palette-type">8va</span>)}
          {unavailable("Ottava bassa", "Octave signs are unavailable", <span className="palette-type">8vb</span>)}
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Rhythm</h2>
        <fieldset
          className="palette-grid"
          aria-label="Note length"
          aria-description={`Current length: ${valueText(value)}`}
          disabled={editingBlocked || beatBlocked}
        >
          {BASES.slice(0, -1).map(baseTool)}
          <Tool
            label="Rest"
            hint="R"
            pressed={cell.kind === "rest"}
            {...rhythmAvailability(!pending && cell.kind === "rest" ? "There is already a rest here" : undefined)}
            onUse={perform({ do: "rest" })}
          >
            <Icon name="rest" />
          </Tool>
          <Tool
            label="Dotted"
            hint="."
            pressed={value.dots === 1}
            {...rhythmAvailability()}
            onUse={perform({ do: "dot" })}
          >
            <PaletteGlyph name="dot" />
          </Tool>
          <Tool
            label="Double-dotted"
            pressed={value.dots === 2}
            {...rhythmAvailability()}
            onUse={perform({ do: "dot", dots: 2 })}
          >
            <PaletteGlyph name="doubleDot" />
          </Tool>
          <Tool
            label="Triplet"
            pressed={triplet}
            {...rhythmAvailability(value.tuplet && !triplet ? "This value has a different tuplet ratio" : undefined)}
            onUse={perform({ do: "triplet" })}
          >
            <PaletteGlyph name="triplet" />
          </Tool>
          {baseTool("hundredTwentyEighth")}
          <Tool
            label="Longer note length"
            hint="+"
            {...rhythmAvailability(duration === 0 ? "Whole is the longest base length" : undefined)}
            onUse={perform({ do: "length", by: 1 })}
          >
            <Icon name="plus" />
          </Tool>
          <Tool
            label="Shorter note length"
            hint="−"
            {...rhythmAvailability(duration === BASES.length - 1 ? "128th is the shortest base length" : undefined)}
            onUse={perform({ do: "length", by: -1 })}
          >
            <Icon name="minus" />
          </Tool>
          <Tool
            label="Tie"
            hint="T"
            pressed={note?.tieTo !== undefined}
            disabled={!tieReady || !tie}
            disabledReason={tieUnavailable(tie, "Select a tone with an eligible next note")}
            onUse={() => {
              if (tie && tieReady) perform(tie)();
            }}
          >
            <PaletteGlyph name="tie" />
          </Tool>
          {planned(rhythmTools, "This notation edit is unavailable")}
          <Tool
            label="Remove tie from previous note"
            disabled={!tieReady || !incomingTie}
            disabledReason={tieUnavailable(incomingTie, "Select a tone that continues a tie")}
            onUse={() => {
              if (incomingTie && tieReady) perform(incomingTie)();
            }}
          >
            <PaletteGlyph name="removeIncomingTie" />
          </Tool>
        </fieldset>
        {(note?.tieMusicXmlIncomingLimited || note?.tieMusicXmlOutgoingLimited) && (
          <p role="status">
            {note.tieMusicXmlIncomingLimited && note.tieMusicXmlOutgoingLimited
              ? "Both ties change spelling or fingering."
              : note.tieMusicXmlIncomingLimited
                ? "The tie from the previous note changes spelling or fingering."
                : "The tie to the next note changes spelling or fingering."}{" "}
            MusicXML export requires matching written pitches and fingering.
          </p>
        )}
      </div>
      <div className="palette-section">
        <h2>Notes</h2>
        <fieldset
          className="palette-grid"
          aria-label="Edit notes"
          disabled={editingBlocked && !passage}
          aria-describedby={conflictHelp ? "technique-help" : undefined}
        >
          {tools(edit, beatBlocked || editingBlocked)}
          <DynamicTools
            editor={editor}
            state={state}
            attackReady={!beatBlocked && dynamicAttackReady}
            barReady={!beatBlocked && dynamicBarReady}
            onUse={onUse}
          >
            {unavailable(
              "Crescendo",
              "Hairpins are unavailable",
              <PaletteGlyph name="crescendo" />,
              "palette-wide-symbol",
            )}
            {unavailable(
              "Diminuendo",
              "Hairpins are unavailable",
              <PaletteGlyph name="diminuendo" />,
              "palette-wide-symbol",
            )}
          </DynamicTools>
          <fieldset className="palette-techniques" aria-labelledby="technique-heading">
            <h3 id="technique-heading">Playing techniques</h3>
            {passageTechniqueKinds.map(renderTechnique)}
            {vibratoStrengths.map((strength) => {
              const gesture = vibratoGesture(state, strength);
              return (
                <Tool
                  key={strength}
                  label={VIBRATO[strength]}
                  pressed={!state.range && note?.vibrato === strength}
                  disabled={beatBlocked || !techniqueReady || gesture === null}
                  onUse={() => {
                    if (gesture) perform(gesture)();
                  }}
                >
                  <PaletteGlyph name={vibratoGlyphs[strength]} />
                </Tool>
              );
            })}
            {vibratoStrengths.map((strength) => {
              const gesture = tremoloBarVibratoGesture(state, strength);
              return (
                <Tool
                  key={strength}
                  label={TREMOLO_BAR_VIBRATO[strength]}
                  pressed={!state.range && !!note && cell.kind === "notes" && cell.tremoloBarVibrato === strength}
                  disabled={beatBlocked || !techniqueReady || gesture === null}
                  onUse={() => {
                    if (gesture) perform(gesture)();
                  }}
                >
                  <PaletteGlyph name={tremoloBarGlyphs[strength]} />
                </Tool>
              );
            })}
            {TRANSITION_KINDS.map((kind) => {
              const gesture = transitionGesture(state, kind);
              return (
                <Tool
                  key={kind}
                  label={TRANSITIONS[kind]}
                  pressed={!state.range && note?.transitionTo?.kind === kind}
                  disabled={beatBlocked || !transitionReady || gesture === null}
                  disabledReason={gesture ? "Bring both notes into view" : "Select an eligible source tone"}
                  onUse={() => {
                    if (gesture && transitionReady) perform(gesture)();
                  }}
                >
                  <PaletteGlyph name={transitionGlyphs[kind]} />
                </Tool>
              );
            })}
            <Tool
              label="Bend"
              pressed={!state.range && note?.bend !== undefined}
              disabled={!onEditBend}
              disabledReason="Select a playable stopped tone in the linked score and TAB"
              onUse={() => onEditBend?.()}
            >
              <PaletteGlyph name="bend" />
            </Tool>
            {localTechniqueKinds.map(renderTechnique)}
            {unavailable("Downstroke", "This playing technique is unavailable", <PaletteGlyph name="downstroke" />)}
            {conflictHelp && <p id="technique-help">{conflictHelp}</p>}
          </fieldset>
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Notation</h2>
        <fieldset className="palette-grid" aria-label="Annotations and notation">
          {unavailable("Chord diagram", "This score annotation is unavailable", <PaletteGlyph name="diagram" />)}
          {unavailable("Scale diagram", "This score annotation is unavailable", <PaletteGlyph name="scale" />)}
          <SectionMarkerTool editor={editor} onEdit={onEditSection} />
          {planned(notationTools, "This score annotation is unavailable")}
          {unavailable("Score text", "Score text placement is unavailable", <span className="palette-type">Txt</span>)}
        </fieldset>
      </div>
      <div className="palette-section">
        <h2>Automation</h2>
        <fieldset className="palette-grid" aria-label="Automation">
          {planned(automationTools, "Automation editing is unavailable")}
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
