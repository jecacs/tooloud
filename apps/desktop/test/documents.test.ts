import type { Cell } from "@too-loud/notation-adapter";
import { expect, test, vi } from "vitest";
import { currentCell, Editor } from "../src/editor/editor.ts";
import { CallError } from "../src/session/port.ts";
import type { ImportPort, Page, ProjectCall, ProjectResult, SessionPort } from "../src/session/protocol.ts";
import { DocumentDesk } from "../src/workspace/DocumentDesk.ts";

function page(session: string, revision: number, fret: number | null, operation: string | null, tabbed: boolean): Page {
  const value = { base: "quarter", dots: 0, tuplet: null } as const;
  const open = { step: "E", alteration: 0, octave: 4 } as const;
  const cell: Cell =
    fret === null
      ? { kind: "space", onset: "0", value }
      : {
          kind: "notes",
          onset: "0",
          value,
          event: `${session}/event`,
          notes: [
            {
              note: `${session}/note`,
              sounding: null,
              written: null,
              midi: 64 + fret,
              stop: { string: 1, fret },
              percussion: null,
              diagnostics: [],
            },
          ],
        };
  return {
    ...(tabbed ? { tabbed: true, scratchDirty: fret !== null } : {}),
    score: {
      session,
      revision: String(revision),
      measureCount: 1,
      measures: [{ measure: "bar", number: 1, meter: { beats: 4, unit: 4 } }],
      parts: [
        {
          part: "part",
          instrument: { kind: "fretted", strings: [{ string: 1, open, midi: 64 }], highestFret: 22, capo: 0 },
          staves: [
            {
              staff: "staff",
              bars: [
                {
                  measure: "bar",
                  clef: "trebleOctaveDown",
                  writtenKey: 0,
                  ladder: [],
                  voices: [{ voice: 1, cells: [cell] }],
                },
              ],
            },
          ],
        },
      ],
    },
    lastOperation: operation,
    staff: "staff",
    voice: 1,
    caret: 0,
    stops: [
      {
        measure: "bar",
        number: 1,
        onset: "0",
        beat: "1",
        cell: 0,
        within: 0,
        event: cell.kind === "notes" ? cell.event : null,
      },
    ],
    canUndo: fret !== null,
    canRedo: fret === null && revision > 0,
  };
}

function memoryPort() {
  const sessions = new Map<string, Page>();
  const openings = new Map<string, Page>();
  let next = 0;
  function read(session: string): Page {
    const current = sessions.get(session);
    if (!current) throw new CallError("closedSession", "The requested score is closed.");
    return current;
  }
  return {
    open: async (_score, _request, operation?: string) => {
      if (!operation) sessions.clear();
      const existing = operation ? openings.get(operation) : undefined;
      if (existing) return read(existing.score.session);
      const session = String(++next);
      const current = page(session, 0, null, null, Boolean(operation));
      sessions.set(session, current);
      if (operation) openings.set(operation, current);
      return current;
    },
    read: async (session) => read(session),
    submit: async ({ session, expected, operation, action }) => {
      const current = read(session);
      expect(current.score.revision).toBe(expected);
      const edit = action.do === "edit" ? action.edits[0] : null;
      const fret = edit?.do === "insertFret" ? edit.stop.fret : null;
      const next = page(session, Number(expected) + 1, fret, operation, current.tabbed === true);
      sessions.set(session, next);
      return {
        page: next,
        reply: {
          result: "done",
          revision: next.score.revision,
          operation,
          change: {
            kind: action.do === "undo" ? "undone" : "edited",
            transaction: `${session}/${operation}`,
            notes: fret === null ? [] : [`${session}/note`],
            events: fret === null ? [] : [`${session}/event`],
          },
        },
      };
    },
    project: async (request) => {
      if (request.action !== "closeProject" && request.action !== "leaveUncertain")
        throw new Error("unexpected project request");
      read(request.session);
      sessions.delete(request.session);
      return { kind: "closed", session: request.session };
    },
  } satisfies SessionPort;
}

async function enter(editor: Editor, digit: number) {
  await editor.perform({ do: "digit", digit });
  await editor.perform({ do: "confirm" });
}

function fretOf(editor: Editor): number | undefined {
  const state = editor.state();
  const cell = state && currentCell(state);
  return cell?.kind === "notes" ? cell.notes[0]?.stop?.fret : undefined;
}

test("two Guitar documents keep separate input and Undo histories at equal revisions", async () => {
  const port = memoryPort();
  const hooks = { activationOf: () => 1, opened: () => {}, existing: async () => {} };
  const first = new Editor(port, undefined, hooks);
  await first.open("guitar");
  await enter(first, 5);
  const second = new Editor(port, undefined, hooks);
  await second.open("guitar");
  await enter(second, 7);

  expect(first.state()?.page.score.revision).toBe("1");
  expect(second.state()?.page.score.revision).toBe("1");
  expect(fretOf(first)).toBe(5);
  expect(fretOf(second)).toBe(7);
  await first.perform({ do: "undo" });
  expect(fretOf(first)).toBeUndefined();
  expect(fretOf(second)).toBe(7);
});

function active(desk: DocumentDesk) {
  const document = desk.state().active;
  if (!document) throw new Error("no active document");
  return document;
}

function saved(id: string): ProjectResult {
  return { kind: "saved", project: { id, dirty: false }, version: "a".repeat(48) };
}

test("the desk switches locally and parks fret input, zoom, layout and master settings", async () => {
  const baseline = memoryPort();
  const open = vi.fn(baseline.open);
  const read = vi.fn(baseline.read);
  const desk = new DocumentDesk({ ...baseline, open, read });
  await desk.open();
  const first = active(desk);
  await enter(first.editor, 5);
  await first.editor.perform({ do: "digit", digit: 1 });
  desk.updateView(first.id, { size: 3, fixedPage: true });
  first.view.scroll = { left: 120, top: 220 };
  first.editor.setPreviewVolume(35);
  first.editor.togglePreviewMute();
  const stop = vi.spyOn(first.editor, "stopPlayback");

  await desk.open();
  const second = active(desk);
  await enter(second.editor, 7);
  expect(second.view).toEqual({ size: 2, fixedPage: false, scroll: null });
  expect(second.editor.previewLevel()).toEqual({ volume: 35, muted: true });
  expect(stop).toHaveBeenCalled();
  second.editor.togglePreviewMute();

  desk.select(first.id, false);
  expect(active(desk)).toBe(first);
  expect(desk.state().focusScore).toBe(false);
  expect(first.view).toEqual({ size: 3, fixedPage: true, scroll: { left: 120, top: 220 } });
  expect(first.editor.previewLevel()).toEqual({ volume: 35, muted: false });
  expect(first.editor.state()?.typed).toBe("1");
  expect(fretOf(first.editor)).toBe(5);
  await first.editor.perform({ do: "cancel" });
  await first.editor.perform({ do: "undo" });
  expect(fretOf(first.editor)).toBeUndefined();
  expect(fretOf(second.editor)).toBe(7);
  expect(desk.state().items.map(({ title, dirty }) => [title, dirty])).toEqual([
    ["Guitar", false],
    ["Guitar", true],
  ]);
  expect(open).toHaveBeenCalledTimes(2);
  expect(read).not.toHaveBeenCalled();

  desk.move(second.id, first.id);
  expect(desk.state().items.map(({ id }) => id)).toEqual([second.id, first.id]);
  desk.cycle(true);
  expect(active(desk)).toBe(second);
});

test("a lost example reply keeps the original Open stamp and adopts it once", async () => {
  const baseline = memoryPort();
  const open = vi.fn(baseline.open);
  open.mockImplementationOnce(async (...args) => {
    await baseline.open(...args);
    throw new Error("lost reply");
  });
  const desk = new DocumentDesk({ ...baseline, open });
  await desk.open();
  expect(desk.state()).toMatchObject({ checkingOpen: true, items: [] });
  await desk.open("piano");
  expect(open).toHaveBeenCalledTimes(1);

  await desk.retryOpen();
  expect(open).toHaveBeenCalledTimes(2);
  expect(open.mock.calls[0]).toEqual(open.mock.calls[1]);
  expect(open.mock.calls[0]?.[2]).toMatch(/^[a-f0-9]{32}$/);
  expect(desk.state()).toMatchObject({ checkingOpen: false, items: [{ id: "1", title: "Guitar" }] });
});

test("reopening a project reconciles a lost Open by checked read, then reselects its existing editor", async () => {
  const baseline = memoryPort();
  const managed = { ...page("project-session", 0, null, null, true), project: { id: "42", dirty: false } };
  const read = vi.fn(async (session: string) => {
    expect(session).toBe("project-session");
    return managed;
  });
  const project = vi.fn(async (request: ProjectCall): Promise<ProjectResult> => {
    if (request.action !== "open" || request.id !== "42") throw new Error("unexpected project request");
    return { kind: "existing", id: "42", session: "project-session" };
  });
  project.mockRejectedValueOnce(new Error("lost reply"));
  const desk = new DocumentDesk({ ...baseline, read, project });
  await desk.open();
  const scratch = active(desk);
  await scratch.editor.openProject("42");
  expect(scratch.editor.project().openRetryId).toBe("42");
  expect(desk.state().items).toHaveLength(1);
  await scratch.editor.openProject("42");
  expect(project.mock.calls[1]).toEqual(project.mock.calls[0]);
  const opened = active(desk);
  expect(opened.editor.state()?.page).toBe(managed);
  expect(desk.state().items[1]).toEqual({ id: "project-session", title: "Project 42", dirty: false });

  desk.select(scratch.id);
  await scratch.editor.openProject("42");
  expect(active(desk)).toBe(opened);
  expect(read).toHaveBeenCalledTimes(1);
  expect(desk.state().items).toHaveLength(2);
});

test("a recovery decision retains its exact authority, token and operation after the reply is lost", async () => {
  const baseline = memoryPort();
  const recovery = { ...page("saved-side", 0, null, null, true), project: { id: "12", dirty: false } };
  const project = vi.fn(async (request: ProjectCall): Promise<ProjectResult> => {
    if (request.action === "open") return { kind: "recovery", id: "12", token: "offer", hasSaved: true };
    if (request.action === "discardRecovery") return { kind: "opened", id: "12", page: recovery };
    throw new Error("unexpected project request");
  });
  project.mockImplementationOnce(async () => ({ kind: "recovery", id: "12", token: "offer", hasSaved: true }));
  project.mockRejectedValueOnce(new Error("lost reply"));
  const desk = new DocumentDesk({ ...baseline, project });
  await desk.open();
  const origin = active(desk);
  await origin.editor.openProject("12");
  await origin.editor.resolveRecovery("discardRecovery");
  expect(origin.editor.project()).toMatchObject({ recoveryRetry: true, prompt: { kind: "recovery" } });
  expect(desk.state().items).toHaveLength(1);
  await origin.editor.resolveRecovery("dismiss");
  expect(project).toHaveBeenCalledTimes(2);
  await origin.editor.retryRecovery();
  expect(project.mock.calls[2]).toEqual(project.mock.calls[1]);
  expect(project.mock.calls[2]?.[0]).toMatchObject({
    action: "discardRecovery",
    session: origin.id,
    revision: "0",
    id: "12",
    token: "offer",
    operation: expect.any(String),
  });
  expect(active(desk).id).toBe("saved-side");
  expect(origin.editor.project().prompt).toBeNull();
});

test("unknown import acceptance protects the origin and opens a named document on exact replay", async () => {
  const baseline = memoryPort();
  const received = page("imported-session", 0, null, null, true);
  const accept = vi.fn(async (token: string, operation: string) => ({
    receipt: { token, operation, session: "imported-session" },
    page: received,
  }));
  for (let attempt = 0; attempt < 3; attempt += 1) accept.mockRejectedValueOnce(new Error("lost reply"));
  const unexpected = () => Promise.reject(new Error("unexpected import request"));
  const imports: ImportPort = {
    accept,
    start: unexpected,
    chunk: unexpected,
    finish: unexpected,
    status: unexpected,
    cancel: unexpected,
  };
  const desk = new DocumentDesk({ ...baseline, imports });
  await desk.open();
  const origin = active(desk);
  await expect(origin.editor.acceptImport("import-token", "exercise.musicxml")).rejects.toThrow("unknown");
  await desk.open();
  expect(active(desk)).toBe(origin);
  expect(desk.state().items).toHaveLength(1);
  await origin.editor.acceptImport("import-token", "exercise.musicxml");
  expect(accept.mock.calls).toEqual(Array(4).fill(accept.mock.calls[0]));
  expect(desk.state().items).toEqual([
    { id: origin.id, title: "Guitar", dirty: false },
    { id: "imported-session", title: "exercise.musicxml", dirty: false },
  ]);
});

test("multi-close gathers every decision before saving or discarding and can be cancelled", async () => {
  const baseline = memoryPort();
  const project = vi.fn(async (call: ProjectCall): Promise<ProjectResult> => {
    if (call.action === "save") return saved("12");
    return baseline.project(call);
  });
  const desk = new DocumentDesk({ ...baseline, project });
  await desk.open();
  const first = active(desk);
  await enter(first.editor, 5);
  await desk.open("electricGuitar6");
  const second = active(desk);
  await enter(second.editor, 7);

  await desk.requestClose(null);
  expect(desk.state().prompt?.title).toBe("Guitar");
  await desk.decideClose("discard");
  expect(desk.state().prompt?.title).toBe("Electric 6");
  expect(project).not.toHaveBeenCalled();
  await desk.decideClose("cancel");
  expect(desk.state().items.map(({ id }) => id)).toEqual([first.id, second.id]);
  expect(project).not.toHaveBeenCalled();

  await desk.requestClose(null, true);
  await desk.decideClose("discard");
  await desk.decideClose("save");
  expect(project.mock.calls.map(([call]) => call)).toEqual([
    expect.objectContaining({ action: "save", session: second.id }),
    expect.objectContaining({ action: "closeProject", session: first.id, discard: true }),
    expect.objectContaining({ action: "closeProject", session: second.id, discard: false, quit: true }),
  ]);
  expect(desk.state().items).toEqual([]);
});

test("pending fret protection and Save failure leave every unclosed score available", async () => {
  const baseline = memoryPort();
  const project = vi.fn(async (_call: ProjectCall): Promise<ProjectResult> => {
    throw new CallError("projectIo", "Could not write saved file.");
  });
  const desk = new DocumentDesk({ ...baseline, project });
  await desk.open();
  const first = active(desk);
  await enter(first.editor, 5);
  await desk.open("electricGuitar6");
  const second = active(desk);
  await enter(second.editor, 7);
  await second.editor.perform({ do: "digit", digit: 1 });

  await desk.requestClose(null);
  expect(desk.state().error).toMatch(/Enter.*Escape/);
  expect(second.editor.state()?.typed).toBe("1");
  expect(project).not.toHaveBeenCalled();

  await second.editor.perform({ do: "cancel" });
  await desk.requestClose(null);
  await desk.decideClose("discard");
  await desk.decideClose("save");
  expect(project).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ action: "save", session: second.id }));
  expect(desk.state()).toMatchObject({
    prompt: null,
    error: null,
    items: [{ id: first.id }, { id: second.id }],
  });
  expect(second.editor.project().error).toBe("Could not write saved file.");
});

test("unknown Close refuses a mismatched reply and retries the same operation before replacing the last tab", async () => {
  const baseline = memoryPort();
  const project = vi.fn(
    async (request: ProjectCall): Promise<ProjectResult> => ({ kind: "closed", session: request.session }),
  );
  project.mockRejectedValueOnce(new Error("lost reply"));
  project.mockRejectedValueOnce(new CallError("closedSession", "The requested authority is unavailable."));
  project.mockRejectedValueOnce(new CallError("sessionUnavailable", "The host is unavailable."));
  project.mockResolvedValueOnce({ kind: "closed", session: "some-other-document" });
  const desk = new DocumentDesk({ ...baseline, project });
  await desk.open();
  const origin = active(desk);
  origin.editor.setPreviewVolume(35);
  await desk.requestClose(origin.id);
  expect(desk.state()).toMatchObject({ checkingClose: true, items: [{ id: origin.id }] });
  for (let attempt = 0; attempt < 3; attempt += 1) {
    await desk.retryClose();
    expect(desk.state()).toMatchObject({ checkingClose: true, items: [{ id: origin.id }] });
  }
  await desk.retryClose();
  expect(project.mock.calls).toEqual(Array(5).fill(project.mock.calls[0]));
  expect(active(desk).id).not.toBe(origin.id);
  expect(active(desk).editor.previewLevel().volume).toBe(35);
  expect(desk.state()).toMatchObject({ checkingClose: false, items: [{ title: "Guitar", dirty: false }] });
});

test("a score opening in the background does not take a live song-information draft away from its owner", async () => {
  const baseline = memoryPort();
  const open = vi.fn(baseline.open);
  const desk = new DocumentDesk({ ...baseline, open });
  await desk.start();
  await desk.start();
  expect(open).toHaveBeenCalledTimes(1);

  const first = active(desk);
  let deliver!: () => void;
  open.mockImplementationOnce(async (...args) => {
    await new Promise<void>((resolve) => {
      deliver = resolve;
    });
    return baseline.open(...args);
  });
  const opening = desk.open();
  const draft = first.editor.beginSongInformation();
  expect(draft?.session).toBe(first.id);

  deliver();
  await opening;
  expect(active(desk)).toBe(first);
  const other = desk.state().items[1];
  expect(other).toBeDefined();
  if (!draft || !other) throw new Error("expected a draft and a second document");
  expect(desk.select(other.id)).toBe(false);
  expect(first.editor.finishSongInformation(draft)).toBe(true);
  expect(desk.select(other.id)).toBe(true);
  expect(active(desk).id).toBe(other.id);
});

test("checked stale Close refreshes only the addressed score and allows a fresh decision", async () => {
  const baseline = memoryPort();
  const read = vi.fn(async (session: string) => page(session, 1, 5, "advanced", true));
  const project = vi.fn(baseline.project);
  project.mockRejectedValueOnce(new CallError("staleRevision", "The score changed."));
  const desk = new DocumentDesk({ ...baseline, read, project });
  await desk.open();
  const first = active(desk);
  await desk.open();
  const second = active(desk);

  await desk.requestClose(first.id);
  expect(first.editor.closeResultUnknown).toBe(false);
  expect(desk.state()).toMatchObject({
    checkingClose: false,
    error: expect.stringContaining("The score changed."),
    items: [
      { id: first.id, dirty: true },
      { id: second.id, dirty: false },
    ],
  });
  expect(read.mock.calls.map(([session]) => session)).toEqual([first.id]);
  expect(second.editor.state()?.page.score.revision).toBe("0");
  expect(active(desk)).toBe(second);

  await desk.requestClose(first.id);
  expect(desk.state().prompt?.id).toBe(first.id);
  await desk.decideClose("discard");
  expect(project.mock.calls[0]?.[0]).toMatchObject({ session: first.id, revision: "0" });
  expect(project.mock.calls[1]?.[0]).toMatchObject({ session: first.id, revision: "1", discard: true });
  const firstClose = project.mock.calls[0]?.[0];
  const secondClose = project.mock.calls[1]?.[0];
  if (firstClose?.action !== "closeProject" || secondClose?.action !== "closeProject")
    throw new Error("expected two checked closes");
  expect(firstClose.operation).not.toBe(secondClose.operation);
  expect(desk.state().items.map(({ id }) => id)).toEqual([second.id]);
});

test("checked stale recovery releases the obsolete offer and a new Open can issue a fresh decision", async () => {
  const baseline = memoryPort();
  const read = vi.fn(async (session: string) => page(session, 1, null, "advanced", true));
  const project = vi.fn(async (request: ProjectCall): Promise<ProjectResult> => {
    if (request.action === "open")
      return { kind: "recovery", id: "12", token: `offer-${request.revision}`, hasSaved: false };
    if (request.action !== "discardRecovery") throw new Error("unexpected project request");
    if (request.revision === "0") throw new CallError("staleRevision", "The score changed.");
    return { kind: "cancelled" };
  });
  const desk = new DocumentDesk({ ...baseline, read, project });
  await desk.open();
  const owner = active(desk);

  await owner.editor.openProject("12");
  await owner.editor.resolveRecovery("discardRecovery");
  expect(desk.state().items.map(({ id }) => id)).toEqual([owner.id]);
  expect(owner.editor.project()).toMatchObject({
    prompt: null,
    recoveryRetry: false,
    error: "The score changed. Open the project again for a new recovery decision.",
  });
  expect(owner.editor.state()?.page.score.revision).toBe("1");
  expect(read.mock.calls.map(([session]) => session)).toEqual([owner.id]);

  await owner.editor.openProject("12");
  await owner.editor.resolveRecovery("discardRecovery");
  const oldDecision = project.mock.calls[1]?.[0];
  const newDecision = project.mock.calls[3]?.[0];
  expect(oldDecision).toMatchObject({ revision: "0", session: owner.id, token: "offer-0" });
  expect(newDecision).toMatchObject({ revision: "1", session: owner.id, token: "offer-1" });
  if (oldDecision?.action !== "discardRecovery" || newDecision?.action !== "discardRecovery")
    throw new Error("expected two recovery decisions");
  expect(oldDecision.operation).not.toBe(newDecision.operation);
  expect(owner.editor.project()).toMatchObject({ prompt: null, recoveryRetry: false, error: null });
});

test("a known retired recovery target ends the decision without adopting another session", async () => {
  const project = vi.fn(async (_request: ProjectCall): Promise<ProjectResult> => {
    throw new CallError("recoveryTargetClosed", "The recovered score has already closed.");
  });
  project
    .mockResolvedValueOnce({ kind: "recovery", id: "12", token: "offer", hasSaved: true })
    .mockRejectedValueOnce(new Error("lost reply"));
  const desk = new DocumentDesk({ ...memoryPort(), project });
  await desk.open();
  const owner = active(desk);
  await owner.editor.openProject("12");
  await owner.editor.resolveRecovery("recover");
  expect(owner.editor.project().recoveryRetry).toBe(true);
  await owner.editor.retryRecovery();
  expect(owner.editor.project()).toMatchObject({
    prompt: null,
    recoveryRetry: false,
    error: "The recovered score has already closed.",
  });
  expect(project.mock.calls[2]).toEqual(project.mock.calls[1]);
  expect(desk.state().items.map((item) => item.id)).toEqual([owner.id]);
  expect(active(desk)).toBe(owner);
});

test("unknown recovery survives missing authority and malformed replies until a matching outcome", async () => {
  const baseline = memoryPort();
  const read = vi.fn(baseline.read);
  const project = vi.fn(async (_request: ProjectCall): Promise<ProjectResult> => ({ kind: "cancelled" }));
  project
    .mockResolvedValueOnce({ kind: "recovery", id: "12", token: "offer", hasSaved: true })
    .mockRejectedValueOnce(new Error("lost reply"))
    .mockRejectedValueOnce(new CallError("closedSession", "This score is no longer open."))
    .mockRejectedValueOnce(new CallError("sessionUnavailable", "The host is unavailable."))
    .mockRejectedValueOnce(new CallError("badAnswer", "The host could not serialize the result."))
    .mockResolvedValueOnce({ kind: "closed", session: "elsewhere" });
  const desk = new DocumentDesk({ ...baseline, read, project });
  await desk.open();
  const owner = active(desk);
  await owner.editor.openProject("12");
  await owner.editor.resolveRecovery("dismiss");
  for (let retry = 0; retry < 4; retry += 1) {
    expect(owner.editor.project()).toMatchObject({ prompt: { kind: "recovery" }, recoveryRetry: true });
    await owner.editor.retryRecovery();
  }
  expect(owner.editor.project()).toMatchObject({ prompt: { kind: "recovery" }, recoveryRetry: true });
  await owner.editor.retryRecovery();
  expect(owner.editor.project()).toMatchObject({ prompt: null, recoveryRetry: false, error: null });
  expect(read).not.toHaveBeenCalled();
  expect(project.mock.calls.slice(1)).toEqual(Array(6).fill(project.mock.calls[1]));
});

test("Save failure on an inactive tab names its owner and aborts Close before discarding anything", async () => {
  const baseline = memoryPort();
  const project = vi.fn(async (_request: ProjectCall): Promise<ProjectResult> => {
    throw new CallError("projectStorage", "Write refused.");
  });
  const desk = new DocumentDesk({ ...baseline, project });
  await desk.open("electricGuitar6");
  const origin = active(desk);
  await enter(origin.editor, 5);
  await desk.open();
  const visible = active(desk);
  await enter(visible.editor, 7);

  await desk.requestClose(null);
  await desk.decideClose("save");
  await desk.decideClose("discard");
  expect(project).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({ action: "save", session: origin.id }));
  expect(desk.state()).toMatchObject({
    error: "Could not save Electric 6. Write refused.",
    items: [{ id: origin.id }, { id: visible.id }],
  });
  expect(active(desk)).toBe(visible);
  expect(visible.editor.project().error).toBeNull();
  desk.select(origin.id);
  expect(desk.state().error).toBeNull();
  expect(origin.editor.project().error).toBe("Write refused.");
});

test("an inactive Save retry clears only its own failure", async () => {
  const project = vi.fn(async (_request: ProjectCall): Promise<ProjectResult> => {
    throw new CallError("projectStorage", "Write refused.");
  });
  const desk = new DocumentDesk({ ...memoryPort(), project });
  await desk.open("electricGuitar6");
  const owner = active(desk);
  await enter(owner.editor, 5);
  await desk.open();
  const other = active(desk);
  await enter(other.editor, 7);
  await desk.open();
  const visible = active(desk);

  await desk.save(owner.id);
  const failure = "Could not save Electric 6. Write refused.";
  expect(desk.state().error).toBe(failure);
  project.mockResolvedValueOnce(saved("1")).mockResolvedValueOnce(saved("2"));
  await desk.save(other.id);
  expect(desk.state().error).toBe(failure);
  await desk.save(owner.id);
  expect(desk.state().error).toBeNull();
  expect(active(desk)).toBe(visible);
  expect(desk.state().items.map((item) => item.dirty)).toEqual([false, false, false]);
});
