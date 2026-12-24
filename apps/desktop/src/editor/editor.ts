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
import { startScore } from "../session/import.ts";
import type {
  Action,
  CaretRequest,
  CaretStop,
  Edit,
  ImportAccepted,
  ImportSelection,
  ImportUpload,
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

/** Something that the musician has to decide. Whatever is typed meanwhile waits for it. */
type Question =
  /** The pitch needs another string. Nothing changes before one is chosen. */
  | {
      readonly kind: "choose";
      readonly message: string;
      readonly choices: readonly Stop[];
      readonly picked: number;
      readonly pitch: Pitch;
    }
  /** The score had changed before the action arrived, or no answer came at all. */
  | { readonly kind: "stale" | "lost"; readonly message: string };

/** What the window says beside the music. */
export type Problem = Question | { readonly kind: "refused"; readonly message: string };

export interface EditorState {
  /** Which score is open. */
  readonly score: ScoreChoice | "imported";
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
  /** How many typed keys wait for the open question. */
  readonly waiting: number;
}

/** Where a click landed, in names of the drawing that was clicked. */
export interface Click {
  /** The score that was on the screen. */
  readonly score: ScoreWindow;
  readonly view: View;
  readonly staff: Name;
  readonly measure: Name;
  /** The place under the pointer, or the start of its cell on another staff. */
  readonly onset: Exact;
  /**
   * For empty time on another staff, whose places the page does not list: the
   * cell, and how far the pointer is inside of it, from 0 to 1.
   */
  readonly inside: { readonly cell: number; readonly within: number } | null;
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
const IMPORT_REPLY_MS = 2000;
const LAST_IMPORT_GENERATION = (1n << 64n) - 1n;

/** A decision may already have reached Rust. Only the same intent can reconcile it. */
export class ImportReplyLost extends Error {
  constructor() {
    super("The import result is still unknown. Check the result to continue.");
  }
}

/**
 * The editor behind the window: a caret, a selection and a queue of gestures.
 *
 * It holds no music of its own. Every gesture runs after the ones before it
 * were answered, on the page that Rust sent last, so fast typing never acts on
 * an old score and nothing typed is lost while an answer is under way.
 *
 * A question to the musician stops the queue. Only a key pressed after the
 * question appeared can answer it.
 */
export class Editor {
  readonly #port: SessionPort;
  readonly #listeners = new Set<() => void>();
  #state: EditorState | null = null;
  #queue: Promise<void> = Promise.resolve();
  /** Ends the open question. Null leaves the matter as it is. */
  #answer: ((choice: number | null) => void) | null = null;
  /** Scores that wait to be opened. What was typed for the old one ends here. */
  #opening = 0;
  /** Counts the moves that were given up. Keys typed after such a move meant another place. */
  #lostMoves = 0;
  /** Keys typed behind a click need that click to find its target. A new click gives them a new target. */
  #pendingClick: { placed: boolean } | null = null;
  /** Gestures that have not run yet. */
  #queued = 0;
  /** Includes work already removed from the gesture queue but still awaiting its answer. */
  #pending = 0;
  #importGeneration = 0n;
  #importDecision: { readonly token: string; readonly operation: string } | null = null;
  #accepting = false;
  #lastGesture = 0;
  /** Keys already waiting when the edit's target disappeared need a fresh click or input. */
  #lostTargetThrough = 0;
  /** Only Undo gestures already waiting need proof of the edit they were meant to undo. */
  #waitingUndo: { through: number; operation: string | null } | null = null;

  constructor(port: SessionPort) {
    this.#port = port;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  };

  state = (): EditorState | null => this.#state;

  get imports(): ImportUpload | undefined {
    return this.#port.imports;
  }

  /** Import must never settle unresolved notes, choices or queued edits on the musician's behalf. */
  requireIdleForImport(): void {
    if (!this.#state || this.#pending > 0 || this.#answer || this.#state.typed !== "" || this.#importDecision)
      throw new Error("Finish or cancel the current input before importing a score.");
  }

  /** Issues the selection before waiting for its upload token. */
  startImport(
    name: string,
    size: number,
    controller: AbortController,
  ): { readonly selection: ImportSelection; readonly reply: ReturnType<typeof startScore> } {
    this.requireIdleForImport();
    const port = this.#port.imports;
    if (!port) throw new Error("Import is unavailable in this window.");
    if (this.#importGeneration === LAST_IMPORT_GENERATION)
      throw new Error("Open a new score before choosing another file.");
    const { session, revision } = this.#now().page.score;
    this.#importGeneration += 1n;
    const selection = { session, revision, generation: this.#importGeneration.toString() };
    return { selection, reply: startScore({ ...selection, name, size }, port, controller) };
  }

  async acceptImport(token: string): Promise<ImportAccepted> {
    const port = this.#port.imports;
    if (!port) throw new Error("Import is unavailable in this window.");
    if (this.#accepting || (this.#importDecision && this.#importDecision.token !== token))
      throw new Error("An import decision is already in progress.");
    if (!this.#importDecision) {
      this.requireIdleForImport();
      this.#importDecision = { token, operation: newOperation() };
    }

    this.#accepting = true;
    try {
      const { operation } = this.#importDecision;
      const { session } = this.#now().page.score;
      for (let attempt = 0; attempt < 3; attempt += 1) {
        let timer: ReturnType<typeof setTimeout> | undefined;
        try {
          // Retiring a reply wait leaves the Rust decision intact. A retry sends the same intent.
          const deadline = new Promise<never>((_, reject) => {
            timer = setTimeout(() => reject(new ImportReplyLost()), IMPORT_REPLY_MS);
          });
          const result = await Promise.race([port.accept(token, operation), deadline]);
          const { receipt, page } = result;
          if (receipt.token !== token || receipt.operation !== operation || receipt.session === session) continue;
          if (page && page.score.session !== receipt.session) continue;
          if (page) this.#showOpened("imported", page);
          this.#importDecision = null;
          return result;
        } catch (error) {
          if (error instanceof Error && "reason" in error) {
            this.#importDecision = null;
            throw error;
          }
        } finally {
          clearTimeout(timer);
        }
      }
      throw new ImportReplyLost();
    } finally {
      this.#accepting = false;
    }
  }

  /** Opens a score and closes the one before. */
  open(score: ScoreChoice): Promise<void> {
    if (this.#importDecision) return Promise.reject(new ImportReplyLost());
    this.#opening += 1;
    this.#answer?.(null);
    return this.#enqueue(async () => {
      this.#opening -= 1;
      const request = { first: 1, count: WINDOW, step: QUARTER, staff: null, voice: 1, caret: null };
      const page = await this.#reach(() => this.#port.open(score, request));
      if (!page) {
        // What was typed since was meant for the score that did not open.
        this.#lostMoves += 1;
        return;
      }
      this.#showOpened(score, page);
    });
  }

  #showOpened(score: EditorState["score"], page: Page): void {
    if (page.score.session !== this.#state?.page.score.session) this.#importGeneration = 0n;
    this.#lostTargetThrough = 0;
    this.#waitingUndo = null;
    const fretted = page.score.parts[0]?.instrument.kind === "fretted";
    this.#set({
      score,
      page,
      caret: page.caret,
      view: fretted ? "tab" : "staff",
      string: 1,
      place: 4,
      selected: null,
      step: QUARTER,
      typed: "",
      problem: null,
      waiting: 0,
    });
    this.#select();
  }

  /** Answers the open question or runs after all earlier gestures. Resolves like `idle`. */
  perform(gesture: Gesture): Promise<void> {
    if (this.#importDecision) return this.idle();
    if (!this.#decide(gesture)) {
      const seen = this.#state?.problem ?? null;
      const moves = this.#lostMoves;
      const click = gesture.do === "click" ? { placed: false } : null;
      if (click) this.#pendingClick = click;
      const anchor = this.#pendingClick;
      const number = ++this.#lastGesture;
      this.#queued += 1;
      if (this.#answer) this.#update({ waiting: this.#queued });
      void this.#enqueue(async () => {
        this.#queued -= 1;
        try {
          if (this.#opening > 0 || moves !== this.#lostMoves) return;
          if (!click && (number <= this.#lostTargetThrough || (anchor && !anchor.placed))) return;
          const placed = await this.#perform(gesture, seen, number);
          if (click && placed === true) {
            click.placed = true;
            this.#lostTargetThrough = 0;
          }
        } finally {
          if (click && this.#pendingClick === click) this.#pendingClick = null;
        }
      }).catch(() => {});
    }
    return this.idle();
  }

  /** Resolves when every gesture so far has been answered, or when a question waits for the musician. */
  idle(): Promise<void> {
    return new Promise((resolve) => {
      const end = () => {
        stop();
        resolve();
      };
      const stop = this.subscribe(() => {
        if (this.#answer) end();
      });
      void this.#queue.then(end);
      if (this.#answer) end();
    });
  }

  #enqueue(work: () => Promise<void>): Promise<void> {
    this.#pending += 1;
    const done = this.#queue.then(work).finally(() => {
      this.#pending -= 1;
    });
    this.#queue = done.catch((error: unknown) => {
      const message = error instanceof Error ? error.message : String(error);
      if (this.#state) this.#update({ problem: { kind: "refused", message } });
    });
    return done;
  }

  // Questions to the musician.

  /** Stops the queue until the musician decides. */
  #ask(question: Question): Promise<number | null> {
    if (this.#opening > 0) return Promise.resolve(null);
    return new Promise((resolve) => {
      this.#answer = (choice) => {
        this.#answer = null;
        if (choice === null) this.#protectWaitingUndo();
        this.#update({ problem: null, waiting: 0 });
        resolve(choice);
      };
      this.#update({ problem: question, waiting: this.#queued });
    });
  }

  /** Uses a gesture for the open question. Returns false if it means something else. */
  #decide(gesture: Gesture): boolean {
    const problem = this.#state?.problem;
    if (!this.#answer || !problem || problem.kind === "refused") return false;
    const count = problem.kind === "choose" ? problem.choices.length : 1;
    const picked = problem.kind === "choose" ? problem.picked : 0;
    // Undo gives up the step in question instead of the one before it.
    if (gesture.do === "cancel" || gesture.do === "undo") this.#answer(null);
    else if (gesture.do === "confirm") this.#answer(picked);
    else if (gesture.do === "choose" && gesture.index < count) this.#answer(gesture.index);
    else if (gesture.do === "line" && problem.kind === "choose") {
      this.#update({ problem: { ...problem, picked: (picked - gesture.by + count) % count } });
    } else return false;
    return true;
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

  /** `seen` is what the window said when the key was pressed. Anything newer stays, because nobody has read it. */
  async #perform(gesture: Gesture, seen: Problem | null, number: number) {
    if (!this.#state) return;
    // The names of another session mean nothing here.
    if (gesture.do === "click" && gesture.click.score.session !== this.#state.page.score.session) return;
    const { problem } = this.#state;
    if (!problem || problem !== seen) return this.#act(gesture, number);
    // The message goes together with what the gesture does. The window would show the old caret in between.
    this.#state = { ...this.#state, problem: null };
    return this.#act(gesture, number).finally(() => this.#update({}));
  }

  async #act(gesture: Gesture, number: number) {
    const { typed, page } = this.#now();
    if (gesture.do === "digit") return this.#digit(gesture.digit);
    if (gesture.do === "cancel") return this.#update({ typed: "" });
    if (typed !== "") {
      if (gesture.do === "eraseDigit") return this.#update({ typed: typed.slice(0, -1) });
      if (gesture.do === "undo" || gesture.do === "redo") {
        // The digit is the last step, so Undo takes back only that. To enter it would end Redo.
        this.#update({ typed: "" });
        if (gesture.do === "undo") return;
      } else {
        // Every other key first enters the digits that are waiting.
        await this.#enterFret(Number(typed));
        if (gesture.do === "confirm") return;
        if (gesture.do !== "click" && number <= this.#lostTargetThrough) return;
      }
    }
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
      case "undo": {
        const waiting = this.#waitingUndo;
        if (waiting && number <= waiting.through && (!waiting.operation || waiting.operation !== page.lastOperation)) {
          return;
        }
        await this.#submit({ do: "undo" });
        return;
      }
      case "redo":
        await this.#submit({ do: "redo" });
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
      return this.#update({ typed: digits });
    }
    await this.#enterFret(Number(digits));
  }

  async #enterFret(fret: number): Promise<boolean> {
    this.#update({ typed: "" });
    const state = this.#now();
    const stop = { string: state.string, fret };
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      const selected = selectedNote(state);
      const note =
        selected?.stop?.string === state.string
          ? selected
          : cell.notes.find((note) => note.stop?.string === state.string);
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
    await this.#writePlace("change", near.pitch);
  }

  /** Writes the pitch at the caret: into the selected note, or as a new one. */
  async #writePlace(how: "change" | "add", explicit?: Pitch): Promise<void> {
    const state = this.#now();
    if (state.view !== "staff") return;
    const note = how === "change" ? selectedNote(state) : null;
    const pitch = explicit ?? pitchAtCaret(state, note);
    if (!pitch) return;
    if (note) return this.#changePitch(note, pitch, null);
    const string = isFretted(state) ? state.string : null;
    const cell = currentCell(state);
    if (cell.kind === "notes") {
      await this.#edit({ do: "addWritten", event: cell.event, pitch, string });
      return;
    }
    await this.#insert(cell, (at, value) => ({ do: "insertWritten", at, value, pitch, string }));
  }

  async #semitone(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (!note?.written) return;
    await this.#changePitch(note, { ...note.written, alteration: note.written.alteration + by }, null);
  }

  /** Plays the same pitch on a neighbouring string. Rust finds the fret. */
  async #otherString(by: -1 | 1): Promise<void> {
    const note = selectedNote(this.#now());
    if (note?.written && note.stop) await this.#changePitch(note, note.written, note.stop.string + by);
  }

  async #changePitch(note: NoteView, pitch: Pitch, string: number | null): Promise<void> {
    await this.#edit({ do: "changePitch", note: note.note, pitch, string });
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
    if (!(await this.#read(this.#caretRequest()))) this.#lostMoves += 1;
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
    else if (!(await this.#read({ number, onset }, number))) {
      this.#lostMoves += 1;
      return;
    }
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

  /**
   * Moves the caret to a click. The score may have changed since, but its names
   * still say which place was meant. If that place is gone, so is the meaning
   * of the keys that were typed after the click. If a longer note covers the
   * place by now, the click means that note.
   */
  async #click(click: Click): Promise<boolean> {
    const { score, staff, measure, onset, inside } = click;
    const { page } = this.#now();
    const listed = page.stops.findIndex((stop) => stop.measure === measure && stop.onset === onset);
    let caret: number | undefined = listed;
    if (staff !== page.staff || listed < 0) {
      // Rust lists the places of one staff at a time. It also knows which note covers the place by now.
      const bar = score.measures.find((bar) => bar.measure === measure)?.number;
      if (!(await this.#read({ measure, onset }, bar, staff))) return false;
      caret = this.#now().caret;
    }
    const now = this.#now();
    if (inside) {
      const { stops, voice } = now.page;
      const [then, own] = [score, now.page.score].map((score) => cellIn(score, staff, voice, measure, inside.cell));
      const isSame = JSON.stringify([then?.onset, then?.value]) === JSON.stringify([own?.onset, own?.value]);
      const distance = (index: number) => Math.abs((stops[index]?.within ?? 0) - inside.within);
      const places = stops.flatMap((stop, index) =>
        isSame && stop.measure === measure && stop.cell === inside.cell ? [index] : [],
      );
      caret = places.sort((a, b) => distance(a) - distance(b))[0];
    }
    if (caret === undefined) return false;
    if (click.note !== null) {
      const cell = currentCell({ ...now, caret });
      if (cell.kind !== "notes" || !cell.notes.some(({ note }) => note === click.note)) return false;
    }
    const { ladder } = currentBar({ ...now, caret });
    this.#update({
      caret,
      view: click.view,
      string: click.string ?? now.string,
      place: click.place === null ? now.place : nearestPlace(ladder, click.place),
    });
    this.#select(click.note ?? undefined);
    return true;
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
    const { selected } = this.#now();
    const reply = await this.#submit({ do: "edit", edits });
    if (reply?.result === "done") return true;
    const pitch = edits.flatMap((edit) => ("pitch" in edit ? [edit.pitch] : []))[0];
    if (!pitch) return false;
    if (reply?.result === "refused" && reply.refusal.choices.length > 0) {
      const { message, choices } = reply.refusal;
      const choice = choices[(await this.#ask({ kind: "choose", message, choices, picked: 0, pitch })) ?? -1];
      if (choice)
        return this.#edit(...edits.map((edit) => ("string" in edit ? { ...edit, string: choice.string } : edit)));
    }
    this.#select(selected);
    return false;
  }

  async #submit(action: Action): Promise<Reply | null> {
    const before = this.#now();
    const { session, revision } = before.page.score;
    const intent: Intent = { session, expected: revision, operation: newOperation(), action };
    const request = this.#request(this.#caretRequest());
    const answer = await this.#reach(() => this.#port.submit(intent, request));
    if (!answer) {
      await this.#refresh(intent.operation, before);
      return null;
    }
    const { reply, page } = answer;
    const through = this.#lastGesture;
    if ((reply.result === "done" && reply.operation !== intent.operation) || !this.#show(page)) {
      this.#protectWaitingUndo();
      return null;
    }
    if (reply.result === "done") {
      if (page.lastOperation === intent.operation) this.#waitingUndo = null;
      else if (reply.change.kind !== "unchanged") this.#protectWaitingUndo();
      const created = reply.change.kind === "edited" ? reply.change : null;
      const note = created?.notes[0] ?? (created?.events[0] ? null : before.selected);
      if (reply.revision !== page.score.revision) {
        const event = created?.events[0] ?? currentStop(before).event;
        if (!hasTarget(currentCell(this.#now()), note, event)) {
          this.#lostTargetThrough = through;
          this.#select();
          return null;
        }
      }
      this.#select(note);
    } else if (reply.result === "refused") {
      this.#protectWaitingUndo();
      this.#update({ problem: { kind: "refused", message: reply.refusal.message } });
    } else {
      const message = "The score had changed. Press Enter to do this again, or Escape to leave it.";
      if ((await this.#ask({ kind: "stale", message })) !== null) return this.#submit(action);
    }
    return reply;
  }

  /**
   * Calls Rust. If no answer comes, it makes exactly the same call again, and
   * after three times it asks the musician. That is safe for an edit too: Rust
   * knows its operation number and never applies it twice.
   */
  async #reach<T>(call: () => Promise<T>): Promise<T | null> {
    do {
      for (let attempt = 0; attempt < 3; attempt += 1) {
        try {
          return await call();
        } catch (error) {
          if (error instanceof Error && "reason" in error) throw error;
        }
      }
      if (!this.#state) throw new Error("No answer came.");
    } while (
      (await this.#ask({
        kind: "lost",
        message: "No answer came. Press Enter to try again, or Escape to leave it.",
      })) !== null
    );
    return null;
  }

  #protectWaitingUndo(): void {
    this.#waitingUndo = { through: this.#lastGesture, operation: null };
  }

  /** Looks once whether an action that was given up had arrived after all. */
  async #refresh(operation: string, before: EditorState): Promise<void> {
    if (this.#opening > 0) return;
    const { session, revision } = before.page.score;
    const waiting = this.#waitingUndo;
    const page = await this.#port.read(session, this.#request(this.#caretRequest())).catch(() => null);
    if (!page || !this.#show(page)) return;
    if (waiting && page.lastOperation === operation) {
      this.#waitingUndo = { ...waiting, operation };
    } else if (waiting && page.score.revision !== revision) {
      const { event } = currentStop(before);
      if (!hasTarget(currentCell(this.#now()), before.selected, event)) this.#lostTargetThrough = waiting.through;
    }
    this.#select(before.selected);
  }

  async #read(caret: CaretRequest, bar?: number, staff?: Name): Promise<boolean> {
    const request = this.#request(caret, bar);
    const { session } = this.#now().page.score;
    const page = await this.#reach(() =>
      this.#port.read(session, staff === undefined ? request : { ...request, staff }),
    );
    return page !== null && this.#show(page);
  }

  /** Only a page for the current session can replace it, and revisions never go backwards. */
  #show(page: Page): boolean {
    const { score } = this.#now().page;
    if (page.score.session !== score.session || BigInt(page.score.revision) < BigInt(score.revision)) return false;
    this.#update({ page, caret: page.caret });
    return true;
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

function hasTarget(cell: Cell, note: Name | null, event: Name | null): boolean {
  if (note !== null) return cell.kind === "notes" && cell.notes.some((own) => own.note === note);
  return cell.kind === "space" ? event === null : cell.event === event;
}

function cellIn(score: ScoreWindow, staff: Name, voice: number, measure: Name, index: number): Cell | undefined {
  const own = score.parts.flatMap((part) => part.staves).find((own) => own.staff === staff);
  const bar = own?.bars.find((bar) => bar.measure === measure);
  return bar?.voices.find((own) => own.voice === voice)?.cells[index];
}

export function selectedNote(state: EditorState): NoteView | null {
  const cell = currentCell(state);
  if (cell.kind !== "notes") return null;
  return cell.notes.find((note) => note.note === state.selected) ?? null;
}

/** The staff position uses a note's written spelling when the cursor is on that selected note. */
export function pitchAtCaret(state: EditorState, note = selectedNote(state)): Pitch | undefined {
  const { ladder } = currentBar(state);
  if (note?.written && placeOf(ladder, note) === state.place) return note.written;
  return ladder.find(({ place }) => place === state.place)?.pitch;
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

/** The place itself, or the last one with a pitch on that side. Drums have no pitches. */
function nearestPlace(ladder: BarView["ladder"], place: number): number {
  const [low = place, high = place] = [ladder[0]?.place, ladder.at(-1)?.place];
  return Math.min(high, Math.max(low, place));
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
