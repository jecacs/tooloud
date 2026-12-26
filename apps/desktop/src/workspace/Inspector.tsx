import type { Clef, Instrument, Name, WrittenValue } from "@too-loud/notation-adapter";
import { type ReactNode, useId, useRef, useState } from "react";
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
} from "../editor/editor.ts";
import { BASE_NAMES, pitchText } from "../editor/words.ts";
import { activeTrack, trackName } from "./overview.ts";
import { type ActivateTrack, TrackButtons } from "./TrackButtons.tsx";

const CLEFS: Readonly<Record<Clef, string>> = {
  treble: "Treble",
  bass: "Bass",
  alto: "Alto",
  tenor: "Tenor",
  trebleOctaveDown: "Treble, octave down",
  bassOctaveDown: "Bass, octave down",
  percussion: "Percussion",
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
          capo: instrument.capo,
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
    instrumentLabel: trackName(instrument, state, partIndex),
    trackNumber: partIndex + 1,
    trackCount: page.score.parts.length,
    staffNumber: staffIndex + 1,
    staffCount: part.staves.length,
    voice: page.voice,
    tuning,
    notation: view === "tab" ? "TAB" : CLEFS[currentBar(state).clef],
    rhythm: rhythm(currentValue(state)),
    content: note ? "Selected note" : CELL_CONTENT[cell.kind],
    note,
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
const PAGES = ["Track", "Song"] as const;
type PageName = (typeof PAGES)[number];

export function Inspector({
  state,
  activateTrack,
}: {
  readonly state: EditorState;
  readonly activateTrack?: ActivateTrack;
}) {
  const facts = inspectorFacts(state);
  const [page, setPage] = useState<PageName>("Track");
  const tabs = useRef<Partial<Record<PageName, HTMLButtonElement>>>({});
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
            tabIndex={page === name ? 0 : -1}
            onClick={() => setPage(name)}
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
              setPage(target);
              tabs.current[target]?.focus();
            }}
          >
            {name}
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
                <Track facts={facts} />
              </>
            ) : (
              <Song facts={facts} />
            ))}
        </div>
      ))}
    </aside>
  );
}

function Track({ facts }: { readonly facts: InspectorFacts }) {
  const { note, tuning } = facts;
  const mark = markedTechnique(note);
  const sounding = mark === "dead" ? "Unpitched stroke" : note?.sounding && pitchText(note.sounding);
  return (
    <>
      <div className="inspector-identity">
        <InstrumentIcon kind={facts.instrumentKind} />
        <div>
          <strong>{facts.instrumentLabel}</strong>
          <small>Track {facts.trackNumber}</small>
        </div>
      </div>
      {tuning && (
        <Section label="Tuning">
          <dl className="inspector-facts">
            <Fact label="Capo">{tuning.capo === 0 ? "None" : tuning.capo}</Fact>
            <Fact label="Highest fret">{tuning.highestFret}</Fact>
          </dl>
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
        </Section>
      )}
      <Section label="Caret">
        <dl className="inspector-facts">
          <Fact label="Staff">{`${facts.staffNumber} of ${facts.staffCount}`}</Fact>
          <Fact label="Voice">{facts.voice}</Fact>
          <Fact label="Notation">{facts.notation}</Fact>
          <Fact label="Rhythm">{facts.rhythm}</Fact>
          <Fact label="At caret">{facts.content}</Fact>
          {note?.percussion && <Fact label="Sound">{note.percussion}</Fact>}
          {note?.written && <Fact label="Written">{pitchText(note.written)}</Fact>}
          {sounding && <Fact label="Sounding">{sounding}</Fact>}
          {note?.stop && <Fact label="Fingering">{`String ${note.stop.string}, fret ${note.stop.fret}`}</Fact>}
          {mark && <Fact label="Technique">{TECHNIQUES[mark]}</Fact>}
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
        <dl className="inspector-facts">
          <Fact label="Project">{project ? `Project ${project.id}` : "Unsaved score"}</Fact>
          {project && <Fact label="Status">{project.dirty ? "Edited" : "Saved"}</Fact>}
          {facts.trackCount > 1 && <Fact label="Tracks">{facts.trackCount}</Fact>}
          <Fact label="Length">{`${facts.total} ${facts.total === 1 ? "bar" : "bars"}`}</Fact>
          <Fact label="Revision">{facts.revision}</Fact>
        </dl>
      </Section>
      <Section label="Position">
        <dl className="inspector-facts">
          {facts.trackCount > 1 && <Fact label="Active track">{facts.instrumentLabel}</Fact>}
          <Fact label="Active bar">{facts.bar}</Fact>
          <Fact label="Beat">{facts.beat}</Fact>
          <Fact label="Meter">{facts.meter ?? "Unavailable"}</Fact>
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

function InstrumentIcon({ kind }: { readonly kind: Instrument["kind"] }) {
  return (
    <svg
      viewBox="0 0 32 32"
      width="32"
      height="32"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
    >
      {kind === "fretted" ? (
        <path d="M17 13 27 3l2 2-10 10c1 3-.1 5-2.6 5.4-1.6.1-1.2 2.4-2.7 4.1-2.6 3.1-7.4 3-10 .2-2.8-3.1-2.7-7.4.4-10 1.7-1.5 4-1.1 4.1-2.7.4-2.5 2.4-3.6 5.4-2.6L17 13ZM9 21l6-6m-8 4 4 4" />
      ) : kind === "pitched" ? (
        <path d="M11 3v9a5 5 0 0 0 10 0V3m-5 14v12m-5 0h10M7 5v6m18-6v6" />
      ) : (
        <>
          <ellipse cx="16" cy="14" rx="12" ry="5" />
          <path d="M4 14v8c0 3 5.4 5 12 5s12-2 12-5v-8M6 17l5 8 5-6 5 6 5-8M8 4l9 9m7-9-5 6" />
        </>
      )}
    </svg>
  );
}
