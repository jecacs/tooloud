import type {
  BarView,
  Cell,
  Exact,
  Name,
  NoteBase,
  NoteView,
  Pitch,
  ScoreWindow,
  Stop,
  View,
  WrittenValue,
} from "@too-loud/notation-adapter";
import type {
  Action,
  CaretRequest,
  CaretStop,
  Edit,
  Intent,
  Page,
  PageRequest,
  Place,
  Reply,
  ScoreChoice,
  SessionPort,
} from "../session/protocol.ts";

/** How many bars the window shows of a long score. */
export const WINDOW = 16;

/** The input durations, from long to short. */
export const BASES: readonly NoteBase[] = ["whole", "half", "quarter", "eighth", "sixteenth", "thirtySecond"];

/** Something that the musician has to know or decide, shown beside the music. */
export type Problem =
  | { readonly kind: "refused"; readonly message: string }
  /** The pitch needs another string. Nothing changes before one is chosen. */
  | {
      readonly kind: "choose";
      readonly message: string;
      readonly choices: readonly Stop[];
      readonly picked: number;
      readonly pitch: Pitch;
      /** What to do on the chosen string. */
      readonly edits: readonly Edit[];
    }
  /** The score had changed before the action arrived. */
  | { readonly kind: "stale"; readonly message: string; readonly action: Action }
  /** No answer came, so nobody knows whether the action arrived. */
  | { readonly kind: "lost"; readonly message: string; readonly intent: Intent };

export interface EditorState {
  readonly page: Page;
  /** The index of the caret in `page.stops`. */
  readonly caret: number;
  readonly view: View;
  /** The string of the caret. The staff uses it for new notes too. */
  readonly string: number;
  /** The place of the caret on the staff: 0 is the bottom line. */
  readonly place: number;
  readonly selected: Name | null;
  /** The input duration. */
  readonly step: WrittenValue;
  /** Digits of a fret that is not entered yet. */
  readonly typed: string;
  readonly problem: Problem | null;
}

/** Where a click landed, in names of the drawing that was clicked. */
export interface Click {
  /** The score that was on the screen. */
  readonly score: ScoreWindow;
  readonly view: View;
  readonly staff: Name;
  readonly measure: Name;
  /** The cell under the pointer, and how far the pointer is inside of it, from 0 to 1. */
  readonly cell: number;
  readonly within: number;
  /** Where the cell begins. */
  readonly onset: Exact;
  /** The line or place beside the notes. */
  readonly string: number | null;
  readonly place: number | null;
  /** The note whose head or fret number was hit. */
  readonly note: Name | null;
}

/** One gesture of the musician. */
export type Gesture =
  | { readonly do: "digit"; readonly digit: number }
  | { readonly do: "confirm" | "addTone" | "cancel" | "eraseDigit" | "delete" | "rest" | "dot" | "undo" | "redo" }
  | { readonly do: "time" | "bar" | "line" | "string" | "semitone" | "length"; readonly by: -1 | 1 }
  | { readonly do: "edge"; readonly to: "first" | "last" }
  | { readonly do: "goto"; readonly bar: number }
  | { readonly do: "view"; readonly view: View }
  | { readonly do: "letter"; readonly letter: Pitch["step"] }
  | { readonly do: "base"; readonly base: NoteBase }
  | { readonly do: "choose"; readonly index: number }
  | { readonly do: "click"; readonly click: Click };

const QUARTER: WrittenValue = { base: "quarter", dots: 0, tuplet: null };

/**
 * The editor behind the window: a caret, a selection and a queue of gestures.
 *
 * It holds no music of its own. Every gesture runs after the ones before it
 * were answered, on the page that Rust sent last, so fast typing never acts on
 * an old score and nothing typed is lost while an answer is under way.
 */
export class Editor {
  readonly #port: SessionPort;
  readonly #listeners = new Set<() => void>();
  #state: EditorState | null = null;
  #queue: Promise<void> = Promise.resolve();

  constructor(port: SessionPort) {
    this.#port = port;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  state = (): EditorState | null => this.#state;

  /** Opens a score and closes the one before. */
  open(score: ScoreChoice): Promise<void> {
    return this.#enqueue(async () => {
      const page = await this.#port.open(score, {
        first: 1,
        count: WINDOW,
        step: QUARTER,
        staff: null,
        voice: 1,
        caret: null,
      });
      const fretted = page.score.parts[0]?.instrument.kind === "fretted";
      this.#set({
        page,
        caret: page.caret,
        view: fretted ? "tab" : "staff",
        string: 1,
        place: 4,
        selected: null,
        step: QUARTER,
        typed: "",
        problem: null,
      });
      this.#select();
    });
  }

  /** Runs one gesture after all earlier ones. */
  perform(gesture: Gesture): Promise<void> {
    return this.#enqueue(() => this.#perform(gesture));
  }

  /** Resolves when every gesture so far has been answered. */
  async idle(): Promise<void> {
    await this.#queue;
  }

  #enqueue(work: () => Promise<void>): Promise<void> {
    const done = this.#queue.then(work);
    this.#queue = done.catch((error: unknown) => {
      if (this.#state) this.#update({ problem: { kind: "refused", message: String(error) } });
    });
    return done;
  }

  #set(state: EditorState): void {
    this.#state = state;
    for (const listener of this.#listeners) listener();
  }

  #update(change: Partial<EditorState>): void {
    this.#set({ ...this.#now(), ...change });
  }

  #now(): EditorState {
    if (!this.#state) throw new Error("no score is open");
    return this.#state;
  }

  async #perform(gesture: Gesture): Promise<void> {
    if (!this.#state) return;
    const { typed, problem, page } = this.#state;
    if (gesture.do === "click") {
      // Such a click hit an older drawing, so nobody knows what it meant.
      const { session, revision } = gesture.click.score;
      if (session !== page.score.session || revision !== page.score.revision) return;
    }
    if (problem?.kind === "choose") return this.#choosing(problem, gesture);
    if (gesture.do === "digit") return this.#digit(gesture.digit);
    if (gesture.do === "cancel") return this.#update({ typed: "", problem: null });
    if (typed !== "") {
      if (gesture.do === "eraseDigit") return this.#update({ typed: typed.slice(0, -1) });
      // Every other key first enters the digits that are waiting.
      const entered = await this.#enterFret(Number(typed));
      if (!entered || gesture.do === "confirm") return;
    } else if (gesture.do === "confirm" && (problem?.kind === "stale" || problem?.kind === "lost")) {
      return this.#again(problem);
    }
    if (this.#now().problem) this.#update({ problem: null });
    switch (gesture.do) {
      case "time":
        return this.#moveInTime(gesture.by);
      case "bar":
        return this.#moveToBar(currentStop(this.#now()).number + gesture.by, "first");
      case "edge":
        return this.#moveToBar(currentStop(this.#now()).number, gesture.to);
      case "goto":
        return this.#moveToBar(Math.min(Math.max(1, gesture.bar), page.score.measureCount), "first");
      case "line":
        return this.#moveLine(gesture.by);
      case "view":
        return this.#changeView(gesture.view);
      case "click":
        return this.#click(gesture.click);
      case "confirm":
        return this.#writePlace("change");
      case "addTone":
        return this.#writePlace("add");
      case "letter":
        return this.#letter(gesture.letter);
      case "semitone":
        return this.#semitone(gesture.by);
      case "string":
        return this.#otherString(gesture.by);
      case "base":
        return this.#setValue({ base: gesture.base, dots: 0, tuplet: null });
      case "length": {
        const value = currentValue(this.#now());
        const base = BASES[BASES.indexOf(value.base) - gesture.by];
        return base ? this.#setValue({ ...value, base }) : undefined;
      }
      case "dot": {
        const value = currentValue(this.#now());
        return this.#setValue({ ...value, dots: value.dots === 0 ? 1 : 0 });
      }
      case "rest":
        return this.#rest();
      case "delete":
      case "eraseDigit":
        return this.#delete();
      case "undo":
      case "redo":
        await this.#submit({ do: gesture.do });
        return;
    }
  }

  // Entry on the TAB.

  /** One digit waits only while a second one could still name a fret. */
  async #digit(digit: number): Promise<void> {
    const { typed, page, view } = this.#now();
    const instrument = page.score.parts[0]?.instrument;
    if (instrument?.kind !== "fretted") return;
    if (view !== "tab") this.#changeView("tab");
    const digits = typed + digit;
    const highest = instrument.highestFret - instrument.capo;
    if (typed === "" && digit > 0 && digit * 10 <= highest) {
      return this.#update({ typed: digits, problem: null });
    }
    await this.#enterFret(Number(digits));
  }

  async #enterFret(fret: number): Promise<boolean> {
    this.#update({ typed: "", problem: null });
    const state = this.#now();
    const stop = { string: state.string, fret };
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      const note = cell.notes.find((note) => note.stop?.string === state.string);
      return this.#edit(
        note ? { do: "changeFret", note: note.note, stop } : { do: "addFret", event: cell.event, stop },
      );
    }
    return this.#insert(cell, (at, value) => ({ do: "insertFret", at, value, stop }));
  }

  /** Puts a new event into empty time, or in the place of a rest. */
  #insert(cell: Cell, edit: (at: Place, value: WrittenValue) => Edit): Promise<boolean> {
    const state = this.#now();
    if (cell.kind === "rest") {
      return this.#edit({ do: "deleteEvent", event: cell.event }, edit(currentPlace(state), cell.value));
    }
    return this.#edit(edit(currentPlace(state), state.step));
  }

  // Entry on the staff.

  async #letter(letter: Pitch["step"]): Promise<void> {
    const state = this.#now();
    if (state.view !== "staff") return;
    const near = currentBar(state)
      .ladder.filter(({ pitch }) => pitch.step === letter)
      .sort((a, b) => Math.abs(a.place - state.place) - Math.abs(b.place - state.place))[0];
    if (!near) return;
    this.#update({ place: near.place });
    await this.#writePlace("change");
  }

  /** Writes the pitch at the caret: into the selected note, or as a new one. */
  async #writePlace(how: "change" | "add"): Promise<void> {
    const state = this.#now();
    if (state.view !== "staff") return;
    const pitch = currentBar(state).ladder.find(({ place }) => place === state.place)?.pitch;
    if (!pitch) return;
    const string = isFretted(state) ? state.string : null;
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      const note = selectedNote(state);
      if (how === "change" && note) return this.#changePitch(note, pitch, null);
      // One string plays one note, so Rust offers the free ones instead.
      const taken = cell.notes.some((note) => note.stop?.string === string);
      await this.#edit({ do: "addWritten", event: cell.event, pitch, string: taken ? null : string });
      return;
    }
    await this.#insert(cell, (at, value) => ({ do: "insertWritten", at, value, pitch, string }));
  }

  async #semitone(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (!note?.written) return;
    const alteration = note.written.alteration + by;
    if (Math.abs(alteration) <= 2) await this.#changePitch(note, { ...note.written, alteration }, null);
  }

  /** Plays the same pitch on a neighbouring string. Rust finds the fret. */
  async #otherString(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (note?.written && note.stop) await this.#changePitch(note, note.written, note.stop.string + by);
  }

  async #changePitch(note: NoteView, pitch: Pitch, string: number | null): Promise<void> {
    await this.#edit({ do: "changePitch", note: note.note, pitch, string });
  }

  async #choosing(problem: Problem & { kind: "choose" }, gesture: Gesture): Promise<void> {
    const { choices, picked, edits } = problem;
    let index = picked;
    switch (gesture.do) {
      case "line":
        return this.#update({
          problem: { ...problem, picked: (picked - gesture.by + choices.length) % choices.length },
        });
      case "choose":
        index = gesture.index;
        break;
      case "confirm":
        break;
      case "cancel":
        this.#update({ problem: null });
        return this.#select();
      default:
        // A decision is open, so other keys wait for it.
        return;
    }
    const choice = choices[index];
    if (!choice) return;
    this.#update({ problem: null });
    await this.#edit(...edits.map((edit) => ("string" in edit ? { ...edit, string: choice.string } : edit)));
  }

  // Rests, durations and deletion.

  async #rest(): Promise<void> {
    const state = this.#now();
    const cell = currentCell(state);
    if (cell.kind === "rest") return;
    if (cell.kind === "space") {
      await this.#edit({ do: "insertRest", at: currentPlace(state), value: state.step });
    } else {
      await this.#edit(
        { do: "deleteEvent", event: cell.event },
        { do: "insertRest", at: currentPlace(state), value: cell.value },
      );
    }
  }

  /** Sets the input duration, and the length of the note or rest at the caret. */
  async #setValue(value: WrittenValue): Promise<void> {
    const cell = currentCell(this.#now());
    if (cell.kind !== "space" && !(await this.#edit({ do: "changeDuration", event: cell.event, value }))) return;
    this.#update({ step: value });
    await this.#read(this.#caretRequest());
  }

  async #delete(): Promise<void> {
    const state = this.#now();
    const cell = currentCell(state);
    const note = selectedNote(state);
    if (note) await this.#edit({ do: "deleteNote", note: note.note });
    else if (cell.kind === "rest") await this.#edit({ do: "deleteEvent", event: cell.event });
  }

  // The caret.

  async #moveInTime(by: -1 | 1): Promise<void> {
    const state = this.#now();
    const caret = state.caret + by;
    if (state.page.stops[caret]) {
      this.#update({ caret });
      return this.#select();
    }
    await this.#moveToBar(currentStop(state).number + by, by > 0 ? "first" : "last");
  }

  async #moveToBar(number: number, onset: "first" | "last"): Promise<void> {
    const { page } = this.#now();
    if (number < 1 || number > page.score.measureCount) return;
    const inBar = page.stops.flatMap((stop, index) => (stop.number === number ? [index] : []));
    const caret = onset === "first" ? inBar[0] : inBar.at(-1);
    if (caret !== undefined) this.#update({ caret });
    else await this.#read({ number, onset }, number);
    this.#select();
  }

  #moveLine(by: -1 | 1): void {
    const state = this.#now();
    if (state.view === "tab") {
      const instrument = state.page.score.parts[0]?.instrument;
      const strings = instrument?.kind === "fretted" ? instrument.strings.length : 1;
      this.#update({ string: Math.min(strings, Math.max(1, state.string - by)) });
      this.#select();
      return;
    }
    const cell = currentCell(state);
    const notes = cell.kind === "notes" ? cell.notes : [];
    const { ladder } = currentBar(state);
    if (ladder.length === 0) {
      // Drums have no pitches to walk through, only the notes of the chord.
      const next = notes[notes.findIndex(({ note }) => note === state.selected) - by];
      if (next) this.#update({ selected: next.note });
      return;
    }
    const place = state.place + by;
    if (!ladder.some((step) => step.place === place)) return;
    // The caret picks up the note it meets. Until then the selected one stays,
    // because the new place may become its pitch.
    const met = notes.find((note) => placeOf(ladder, note) === place);
    this.#update({ place, selected: met?.note ?? state.selected });
  }

  #changeView(view: View): void {
    const state = this.#now();
    if (state.view === view || (view === "tab" && !isFretted(state))) return;
    const note = selectedNote(state);
    this.#update({ view, string: note?.stop?.string ?? state.string });
    this.#select(note?.note);
  }

  async #click(click: Click): Promise<void> {
    const { staff, measure, onset } = click;
    // Rust lists the places of one staff at a time.
    if (staff !== this.#now().page.staff) await this.#read({ measure, onset }, undefined, staff);
    const now = this.#now();
    // Empty time has more places than cells, so take the nearest one.
    const distance = (index: number) => Math.abs((now.page.stops[index]?.within ?? 0) - click.within);
    const [caret] = now.page.stops
      .flatMap((stop, index) => (stop.measure === measure && stop.cell === click.cell ? [index] : []))
      .sort((a, b) => distance(a) - distance(b));
    this.#update({
      caret: caret ?? now.caret,
      view: click.view,
      string: click.string ?? now.string,
      place: click.place ?? now.place,
    });
    this.#select(click.note ?? undefined);
  }

  /**
   * Finds the note that belongs to the caret and lines the caret up with it.
   *
   * On the TAB that is the note on the string of the caret. On the staff it is
   * the wanted note, else the nearest one.
   */
  #select(wanted?: Name | null): void {
    const state = this.#now();
    const cell = currentCell(state);
    const notes = cell.kind === "notes" ? cell.notes : [];
    if (state.view === "tab") {
      const note =
        notes.find((note) => note.note === wanted) ?? notes.find((note) => note.stop?.string === state.string);
      this.#update({ selected: note?.note ?? null, string: note?.stop?.string ?? state.string });
      return;
    }
    const { ladder } = currentBar(state);
    const distance = (note: NoteView) => Math.abs((placeOf(ladder, note) ?? state.place) - state.place);
    const nearest = [...notes].sort((a, b) => distance(a) - distance(b))[0];
    const note = notes.find((note) => note.note === wanted) ?? nearest;
    this.#update({
      selected: note?.note ?? null,
      place: (note && placeOf(ladder, note)) ?? state.place,
      string: note?.stop?.string ?? state.string,
    });
  }

  // The calls to Rust.

  async #edit(...edits: Edit[]): Promise<boolean> {
    const reply = await this.#submit({ do: "edit", edits });
    if (reply?.result === "refused" && reply.refusal.choices.length > 0) {
      const { message, choices } = reply.refusal;
      const pitch = edits.flatMap((edit) => ("pitch" in edit ? [edit.pitch] : []))[0];
      if (pitch) this.#update({ problem: { kind: "choose", message, choices, picked: 0, pitch, edits } });
    }
    return reply?.result === "done";
  }

  #submit(action: Action): Promise<Reply | null> {
    const { score } = this.#now().page;
    return this.#send({
      session: score.session,
      expected: score.revision,
      operation: newOperation(),
      action,
    });
  }

  /**
   * Sends one action. If no answer comes, it sends exactly the same request
   * again: Rust knows the operation number and never applies it twice.
   */
  async #send(intent: Intent): Promise<Reply | null> {
    const before = this.#now();
    let answer: Awaited<ReturnType<SessionPort["submit"]>> | null = null;
    for (let attempt = 0; attempt < 3 && !answer; attempt += 1) {
      try {
        answer = await this.#port.submit(intent, this.#request(this.#caretRequest()));
      } catch (error) {
        if (error instanceof Error && "reason" in error) throw error;
      }
    }
    if (!answer) {
      this.#update({
        problem: { kind: "lost", message: "No answer came. Press Enter to send it again.", intent },
      });
      return null;
    }
    const { reply, page } = answer;
    this.#show(page);
    if (reply.result === "done") {
      const created = reply.change.kind === "edited" ? reply.change.notes[0] : undefined;
      this.#select(created ?? before.selected);
    } else if (reply.result === "refused") {
      this.#update({ problem: { kind: "refused", message: reply.refusal.message } });
    } else {
      this.#update({
        problem: {
          kind: "stale",
          message: "The score had changed. Press Enter to do this again, or Escape to leave it.",
          action: intent.action,
        },
      });
    }
    return reply;
  }

  async #again(problem: Problem & { kind: "stale" | "lost" }): Promise<void> {
    this.#update({ problem: null });
    if (problem.kind === "lost") await this.#send(problem.intent);
    else await this.#submit(problem.action);
  }

  async #read(caret: CaretRequest, bar?: number, staff?: Name): Promise<void> {
    const request = this.#request(caret, bar);
    const page = await this.#port.read(
      this.#now().page.score.session,
      staff === undefined ? request : { ...request, staff },
    );
    this.#show(page);
  }

  /** Shows a page unless a newer one of the same session is there already. */
  #show(page: Page): void {
    const { score } = this.#now().page;
    const older = page.score.session === score.session && BigInt(page.score.revision) < BigInt(score.revision);
    if (!older) this.#update({ page, caret: page.caret });
  }

  #caretRequest(): CaretRequest {
    const { measure, onset } = currentStop(this.#now());
    return { measure, onset };
  }

  /** Asks for the bars on the screen, or for half a window more in the direction of `bar`. */
  #request(caret: CaretRequest, bar?: number): PageRequest {
    const { page, step } = this.#now();
    let first = page.score.measures[0]?.number ?? 1;
    if (bar !== undefined && bar < first) first = Math.max(1, bar - WINDOW / 2 + 1);
    if (bar !== undefined && bar >= first + WINDOW) first = bar - WINDOW / 2;
    return { first, count: WINDOW, step, staff: page.staff, voice: page.voice, caret };
  }
}

/** A fresh number for each intent of the musician. */
function newOperation(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

// What the caret stands on.

export function currentStop(state: EditorState): CaretStop {
  const stop = state.page.stops[state.caret];
  if (!stop) throw new Error("the caret has no place");
  return stop;
}

export function currentBar(state: EditorState): BarView {
  const { measure } = currentStop(state);
  for (const part of state.page.score.parts) {
    for (const staff of part.staves) {
      if (staff.staff !== state.page.staff) continue;
      const bar = staff.bars.find((bar) => bar.measure === measure);
      if (bar) return bar;
    }
  }
  throw new Error("the caret has no bar");
}

export function currentCell(state: EditorState): Cell {
  const voice = currentBar(state).voices.find(({ voice }) => voice === state.page.voice);
  const cell = voice?.cells[currentStop(state).cell];
  if (!cell) throw new Error("the caret has no cell");
  return cell;
}

export function selectedNote(state: EditorState): NoteView | null {
  const cell = currentCell(state);
  if (cell.kind !== "notes") return null;
  return cell.notes.find((note) => note.note === state.selected) ?? null;
}

/** The length of the note or rest at the caret, or what a new one would get. */
export function currentValue(state: EditorState): WrittenValue {
  const cell = currentCell(state);
  return cell.kind === "space" ? state.step : cell.value;
}

/** Where a note stands on the staff. An accidental does not move it. */
function placeOf(ladder: BarView["ladder"], { written }: NoteView): number | undefined {
  return ladder.find(({ pitch }) => pitch.step === written?.step && pitch.octave === written.octave)?.place;
}

function currentPlace(state: EditorState): Place {
  const { measure, onset } = currentStop(state);
  return { staff: state.page.staff, voice: state.page.voice, measure, onset };
}

export function isFretted(state: EditorState): boolean {
  return state.page.score.parts.some(
    (part) => part.instrument.kind === "fretted" && part.staves.some(({ staff }) => staff === state.page.staff),
  );
}
