import { isStandardBass, type Name, type TransitionKind, type WrittenValue } from "@too-loud/notation-adapter";
import { type ReactNode, useId, useRef } from "react";
import { bendPeak, bendText } from "../editor/bend.ts";
import {
  currentBar,
  currentCell,
  currentStop,
  currentValue,
  type EditorState,
  isFretted,
  markedTechnique,
  pitchAtCaret,
  selectedNote,
  TECHNIQUES,
  VIBRATO,
} from "../editor/editor.ts";
import { TRANSITIONS } from "../editor/transitions.ts";
import { TREMOLO_BAR_VIBRATO } from "../editor/tremolo-bar.ts";
import { namePitch } from "../editor/tuning.ts";
import { BASE_NAMES, PICK_STROKES, pitchText } from "../editor/words.ts";
import { CLEF_LABELS } from "./bar-context-values.ts";
import { INSPECTOR_KEYS, type InspectorPage } from "./Frame.tsx";
import { InstrumentIcon } from "./InstrumentIcon.tsx";
import { activeTrack, trackName } from "./overview.ts";
import { type ActivateTrack, TrackButtons } from "./TrackButtons.tsx";

const TRANSITION_PREVIEW: Readonly<Record<TransitionKind, string>> = {
  shiftSlide: "Glide and pick again",
  legatoSlide: "Glide without picking again",
  hammerOn: "Step up without picking again",
  pullOff: "Step down without picking again",
};

const CELL_CONTENT = { space: "Empty", rest: "Rest", notes: "No note selected" };

function rhythm({ base, dots, tuplet }: WrittenValue): string {
  const name = `${BASE_NAMES[base]}${dots === 0 ? "" : `, ${dots} ${dots === 1 ? "dot" : "dots"}`}`;
  return tuplet ? `${name} (${tuplet.actual}:${tuplet.normal})` : name;
}

interface FretMarker {
  readonly note: Name;
  readonly fret: number;
  readonly selected: boolean;
}

export function inspectorFacts(state: EditorState) {
  const { page, view } = state;
  const { measure, number, beat } = currentStop(state);
  const { part, index: partIndex } = activeTrack(state);
  const staffIndex = part.staves.findIndex(({ staff }) => staff === page.staff);

  const cell = currentCell(state);
  const note = selectedNote(state);
  const pitch = view === "staff" ? pitchAtCaret(state, note) : undefined;
  const instrument = part.instrument;
  const markers = new Map<number, FretMarker[]>();
  if (cell.kind === "notes") {
    for (const other of cell.notes) {
      if (!other.stop) continue;
      const { string, fret } = other.stop;
      const onString = markers.get(string) ?? [];
      onString.push({ note: other.note, fret, selected: other.note === note?.note });
      markers.set(string, onString);
    }
  }
  // On the staff the remembered TAB string can differ from the selected chord tone.
  const highlightedString = view === "tab" ? state.string : note?.stop?.string;
  const tuning =
    instrument.kind === "fretted" && isFretted(state)
      ? {
          capo: isStandardBass(instrument) ? null : instrument.capo,
          highestFret: instrument.highestFret,
          highlightLabel: view === "tab" ? "caret string" : "selected note’s string",
          strings: instrument.strings.map(({ string, open }) => ({
            string,
            pitch: pitchText(open),
            selected: string === highlightedString,
            markers: markers.get(string) ?? [],
          })),
        }
      : null;
  const meter = page.score.measures.find((bar) => bar.measure === measure)?.meter;
  return {
    instrumentKind: instrument.kind,
    instrumentLabel: trackName(instrument, state, partIndex, "full"),
    trackNumber: partIndex + 1,
    trackCount: page.score.parts.length,
    staffNumber: staffIndex + 1,
    staffCount: part.staves.length,
    voice: page.voice,
    tuning,
    notation: view === "tab" ? "TAB" : CLEF_LABELS[currentBar(state).clef],
    rhythm: rhythm(currentValue(state)),
    content: note ? "Selected note" : CELL_CONTENT[cell.kind],
    note,
    beatText: note && cell.kind === "notes" ? cell.beatText : undefined,
    pickStroke: note && cell.kind === "notes" ? cell.pickStroke : undefined,
    tremoloBarVibrato: note && cell.kind === "notes" ? cell.tremoloBarVibrato : undefined,
    caretPitch: pitch && pitchText(pitch),
    bar: number,
    beat,
    meter: meter === null ? "Unmetered" : meter && `${meter.beats}/${meter.unit}`,
    first: page.score.measures[0]?.number ?? number,
    last: page.score.measures.at(-1)?.number ?? number,
    total: page.score.measureCount,
    revision: page.score.revision,
    project: page.project,
    tempo: page.constantQuarterTempo,
  };
}

type InspectorFacts = ReturnType<typeof inspectorFacts>;
const PAGES = ["Song", "Track"] as const;

const PAGE_GLYPHS: Readonly<Record<InspectorPage, string>> = {
  Song: "M3.5 2h5l2 2v8h-7zM5 6.5h4M5 9h4",
  Track: "M3 2v3m0 3v4M7 2v6m0 3v1m4-10v1m0 3v6M1.5 5h3v3h-3zm4 3h3v3h-3zm4-5h3v3h-3z",
};

export function Inspector({
  state,
  activateTrack,
  songInformation,
  setupControls,
  trackActions,
  selection,
}: {
  readonly state: EditorState;
  readonly activateTrack?: ActivateTrack;
  readonly songInformation?: ReactNode;
  readonly setupControls?: ReactNode;
  readonly trackActions?: ReactNode;
  readonly selection?: { readonly page: InspectorPage; readonly select: (page: InspectorPage) => void };
}) {
  const facts = inspectorFacts(state);
  const page = selection?.page ?? "Track";
  const tabs = useRef<Partial<Record<InspectorPage, HTMLButtonElement>>>({});
  const id = useId();

  return (
    <aside className="inspector" aria-label="Inspector">
      <div className="inspector-tabs" role="tablist" aria-label="Inspector pages">
        {PAGES.map((name, index) => (
          <button
            key={name}
            type="button"
            ref={(button) => {
              if (button) tabs.current[name] = button;
            }}
            id={`${id}-${name}-tab`}
            role="tab"
            aria-selected={page === name}
            aria-controls={`${id}-${name}`}
            aria-keyshortcuts={INSPECTOR_KEYS[name]}
            title={`${name} (${INSPECTOR_KEYS[name]})`}
            tabIndex={page === name ? 0 : -1}
            onClick={() => selection?.select(name)}
            onKeyDown={(event) => {
              if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
              const direction = event.key === "ArrowLeft" ? -1 : event.key === "ArrowRight" ? 1 : 0;
              const target =
                direction !== 0
                  ? PAGES[(index + direction + PAGES.length) % PAGES.length]
                  : event.key === "Home"
                    ? PAGES[0]
                    : event.key === "End"
                      ? PAGES.at(-1)
                      : undefined;
              if (!target) return;
              event.preventDefault();
              selection?.select(target);
              tabs.current[target]?.focus();
            }}
          >
            <svg viewBox="0 0 14 14" width="13" height="13" aria-hidden="true" fill="none" stroke="currentColor">
              <path d={PAGE_GLYPHS[name]} />
            </svg>
            <span>{name}</span>
          </button>
        ))}
      </div>
      {PAGES.map((name) => (
        <div
          key={name}
          className="inspector-page"
          id={`${id}-${name}`}
          role="tabpanel"
          aria-labelledby={`${id}-${name}-tab`}
          tabIndex={page === name ? 0 : -1}
          hidden={page !== name}
        >
          {page === name &&
            (name === "Track" ? (
              <>
                {activateTrack && <TrackButtons state={state} activateTrack={activateTrack} />}
                <Track facts={facts} setupControls={setupControls} trackActions={trackActions} />
              </>
            ) : (
              <>
                {songInformation}
                <Song facts={facts} />
              </>
            ))}
        </div>
      ))}
    </aside>
  );
}

function Track({
  facts,
  setupControls,
  trackActions,
}: {
  readonly facts: InspectorFacts;
  readonly setupControls?: ReactNode;
  readonly trackActions?: ReactNode;
}) {
  const { beatText, note, pickStroke, tuning, tremoloBarVibrato } = facts;
  const mark = markedTechnique(note);
  const technique = note?.vibrato ? VIBRATO[note.vibrato] : mark && TECHNIQUES[mark];
  const harmonic = note?.harmonic;
  const sounding = mark === "dead" ? "Unpitched stroke" : note?.sounding && pitchText(note.sounding);
  const previewPitch = note?.bend
    ? `Bend up to +${bendPeak(note.bend) / 2} semitones`
    : mark === "dead"
      ? "Unpitched"
      : note?.vibrato && tremoloBarVibrato
        ? "Note and tremolo-bar vibrato"
        : note?.vibrato
          ? "Note vibrato"
          : "Tremolo-bar vibrato";
  return (
    <>
      <div className="inspector-identity" data-track={facts.trackNumber}>
        <InstrumentIcon kind={facts.instrumentKind} />
        <div>
          <strong>{facts.instrumentLabel}</strong>
          <small>Track {facts.trackNumber}</small>
        </div>
        {trackActions}
      </div>
      {tuning && (
        <Section label="Tuning">
          {setupControls}
          <ul className="inspector-tuning" aria-label="Open string pitches">
            {tuning.strings.map(({ string, pitch, selected, markers }) => (
              <li key={string} className="inspector-string" data-selected={selected || undefined}>
                <span className="inspector-string-number">
                  <span className="panel-sr">String </span>
                  {string}
                  {selected && <span className="panel-sr">, {tuning.highlightLabel}</span>}
                </span>
                <span className="inspector-open">{pitch}</span>
                <span className="inspector-wire">
                  {markers.map(({ note, fret, selected }) => (
                    <span key={note} className="inspector-fret" data-selected={selected || undefined}>
                      <span className="panel-sr">{selected ? "Selected fret " : "Fret "}</span>
                      {fret}
                    </span>
                  ))}
                </span>
              </li>
            ))}
          </ul>
          <dl className="inspector-facts">
            {tuning.capo !== null && <Fact label="Capo">{tuning.capo === 0 ? "None" : tuning.capo}</Fact>}
            <Fact label="Highest fret">{tuning.highestFret}</Fact>
          </dl>
        </Section>
      )}
      <Section label="Caret">
        <dl className="inspector-facts inspector-selection">
          <Fact label="At caret">{facts.content}</Fact>
          {note?.percussion && <Fact label="Sound">{note.percussion}</Fact>}
          {note?.written && <Fact label="Written">{pitchText(note.written)}</Fact>}
          {sounding &&
            (harmonic && note ? (
              <Fact label="Stopped pitch">{`${sounding} (MIDI ${note.midi})`}</Fact>
            ) : (
              <Fact label="Sounding">{sounding}</Fact>
            ))}
          {note?.stop && <Fact label="Fingering">{`String ${note.stop.string}, fret ${note.stop.fret}`}</Fact>}
          {technique && <Fact label="Technique">{technique}</Fact>}
          {harmonic && (
            <>
              <Fact label="Preview pitch">{`${namePitch(harmonic.key, "sharps")} (MIDI ${harmonic.key})`}</Fact>
              <Fact label="Touch fret">{harmonic.touch}</Fact>
            </>
          )}
          {note?.bend && <Fact label="Bend">{bendText(note.bend)}</Fact>}
          {note?.transitionFrom && <Fact label="From previous note">{TRANSITIONS[note.transitionFrom.kind]}</Fact>}
          {note?.transitionTo && <Fact label="To next note">{TRANSITIONS[note.transitionTo.kind]}</Fact>}
          {note?.transitionFrom && (
            <Fact label="Preview into note">{TRANSITION_PREVIEW[note.transitionFrom.kind]}</Fact>
          )}
          {note?.transitionTo && <Fact label="Preview to next">{TRANSITION_PREVIEW[note.transitionTo.kind]}</Fact>}
          {pickStroke && <Fact label="Pick stroke">{PICK_STROKES[pickStroke]}</Fact>}
          {beatText && (
            <Fact label="Beat text">
              <span className="beat-text">{beatText}</span>
            </Fact>
          )}
          {tremoloBarVibrato && <Fact label="Tremolo-bar vibrato">{TREMOLO_BAR_VIBRATO[tremoloBarVibrato]}</Fact>}
          {(note?.bend || note?.vibrato || tremoloBarVibrato) && <Fact label="Preview pitch">{previewPitch}</Fact>}
          <Fact label="Rhythm">{facts.rhythm}</Fact>
          <Fact label="Staff">{`${facts.staffNumber} of ${facts.staffCount}`}</Fact>
          <Fact label="Voice">{facts.voice}</Fact>
          <Fact label="Notation">{facts.notation}</Fact>
          {facts.caretPitch && facts.caretPitch !== (note?.written && pitchText(note.written)) && (
            <Fact label="Caret pitch">{facts.caretPitch}</Fact>
          )}
        </dl>
      </Section>
    </>
  );
}

function Song({ facts }: { readonly facts: InspectorFacts }) {
  const { project, tempo } = facts;
  return (
    <>
      <Section label="Score">
        <dl className="inspector-facts inspector-project">
          <Fact label="Project">{project ? `Project ${project.id}` : "Unsaved score"}</Fact>
          {project && <Fact label="Status">{project.dirty ? "Edited" : "Saved"}</Fact>}
          <Fact label="Tracks">{facts.trackCount}</Fact>
          <Fact label="Length">{`${facts.total} ${facts.total === 1 ? "bar" : "bars"}`}</Fact>
          <Fact label="Revision">{facts.revision}</Fact>
        </dl>
      </Section>
      <Section label="Position">
        <dl className="inspector-facts">
          <Fact label="Active track">{facts.instrumentLabel}</Fact>
          <Fact label="Active bar">{facts.bar}</Fact>
          <Fact label="Beat">{facts.beat}</Fact>
          <Fact label="Meter">{facts.meter ?? "Unavailable"}</Fact>
          <Fact label="Notation">{facts.notation}</Fact>
          <Fact label="Playback tempo">
            {tempo === null ? "Variable" : tempo === undefined ? "Unavailable" : `♩ = ${tempo}`}
          </Fact>
          <Fact label="Window">{facts.first === facts.last ? facts.first : `${facts.first}–${facts.last}`}</Fact>
        </dl>
      </Section>
    </>
  );
}

function Section({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <details className="inspector-section" open>
      <summary>{label}</summary>
      {children}
    </details>
  );
}

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}
