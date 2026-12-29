import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Page, ProjectResult } from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;
beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-ties-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});
afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (library) await rm(library, { recursive: true, force: true });
  }
});

// Keep the setup from the project's original guitar fixture and write new exercises.
const fixture = new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url);
const quarter = "<type>quarter</type>";
const triplet =
  "<type>eighth</type>" +
  "<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>";
const rest = (value: string, duration = 1) => `<note><rest/><duration>${duration}</duration>${value}</note>`;
function note(pitch: string, string: number, fret: number, value: string, chord = false, ...markers: string[]) {
  const sound = markers.map((type) => `<tie type="${type}"/>`).join("");
  const ink = markers.map((type) => `<tied type="${type}"/>`).join("");
  return (
    `<note>${chord ? "<chord/>" : ""}<pitch><step>${pitch}</step><octave>5</octave></pitch>` +
    `<duration>1</duration>${sound}${value}<notations>${ink}<technical><string>${string}</string>` +
    `<fret>${fret}</fret></technical></notations></note>`
  );
}

async function setup() {
  const [header] = (await readFile(fixture, "utf8")).split("      <note>");
  if (!header) throw new Error("Missing the guitar fixture setup.");
  return header;
}

async function source() {
  return Buffer.from(
    (await setup()) +
      rest(quarter).repeat(3) +
      note("E", 1, 0, quarter, false, "start") +
      note("C", 2, 1, quarter, true) +
      '</measure><measure number="2">' +
      note("D", 2, 3, quarter) +
      note("E", 1, 0, quarter, true, "stop", "start") +
      note("E", 1, 0, quarter, false, "stop") +
      rest(quarter).repeat(2) +
      "</measure></part></score-partwise>",
  );
}

async function unisonSource() {
  const header = (await setup()).replace("<divisions>1</divisions>", "<divisions>3</divisions>");
  const fullBar = rest("<type>whole</type>", 12);
  const threeQuarters = rest(quarter, 3).repeat(3);
  const emptyPrefix = Array.from(
    { length: 14 },
    (_, index) => `<measure number="${index + 2}">${fullBar}</measure>`,
  ).join("");
  return Buffer.from(
    header +
      fullBar +
      "</measure>" +
      emptyPrefix +
      '<measure number="16">' +
      threeQuarters +
      rest(triplet).repeat(2) +
      note("E", 1, 0, triplet, false, "start") +
      "</measure>" +
      '<measure number="17">' +
      note("E", 2, 5, triplet) +
      note("E", 1, 0, triplet, true, "stop", "start") +
      note("E", 1, 0, triplet, false, "stop") +
      rest(triplet) +
      threeQuarters +
      "</measure></part></score-partwise>",
  );
}

const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const arcs = (window: Window, view: "tab" | "staff") =>
  window.page.locator(`.drawing svg path[data-tie="${view}"]:visible`);
const tones = (page: Page) =>
  page.score.parts[0]?.staves[0]?.bars.flatMap(
    (bar) => bar.voices[0]?.cells.flatMap((cell) => (cell.kind === "notes" ? cell.notes : [])) ?? [],
  ) ?? [];
const chain = (page: Page) => tones(page).filter(({ stop }) => stop?.string === 1);

function writtenOccurrences(page: Page) {
  const occurrences = page.score.parts.flatMap((part, partIndex) =>
    part.staves.flatMap((staff, staffIndex) =>
      staff.bars.flatMap((bar, barIndex) =>
        bar.voices.flatMap(({ voice, cells }) =>
          cells.flatMap((cell) =>
            cell.kind === "notes"
              ? cell.notes.map((tone) => ({
                  at: [
                    partIndex + 1,
                    staffIndex + 1,
                    voice,
                    page.score.measures[barIndex]?.number,
                    cell.onset,
                    tone.stop?.string,
                  ],
                  value: cell.value,
                  tone,
                }))
              : [],
          ),
        ),
      ),
    ),
  );
  const locations = new Map(occurrences.map(({ at, tone }) => [tone.note, at]));
  expect(locations.size).toBe(occurrences.length);
  expect(new Set(occurrences.map(({ at }) => JSON.stringify(at))).size).toBe(occurrences.length);
  const position = (name: string | undefined) => {
    if (name === undefined) return undefined;
    const at = locations.get(name);
    if (!at) throw new Error("A relationship references a tone outside the written exercise.");
    return at;
  };
  const transition = <Link extends { readonly note: string }>(relation: Link | undefined) =>
    relation && { ...relation, note: position(relation.note) };
  return occurrences.map(
    ({
      value,
      tone: { note, tieFrom, tieTo, tieCandidate, transitionFrom, transitionTo, transitionCandidate, ...tone },
    }) => ({
      at: position(note),
      value,
      ...tone,
      tieFrom: position(tieFrom),
      tieTo: position(tieTo),
      tieCandidate: position(tieCandidate),
      transitionFrom: transition(transitionFrom),
      transitionTo: transition(transitionTo),
      transitionCandidate: transition(transitionCandidate),
    }),
  );
}

function checkChain(page: Page) {
  const high = chain(page);
  expect(high).toHaveLength(3);
  const [head, middle, tail] = high;
  if (!head || !middle || !tail) throw new Error("Missing the three tied occurrences.");
  expect(head.tieFrom).toBeUndefined();
  expect(head.tieTo).toBe(middle.note);
  expect(middle.tieFrom).toBe(head.note);
  expect(middle.tieTo).toBe(tail.note);
  expect(tail.tieFrom).toBe(middle.note);
  expect(tail.tieTo).toBeUndefined();
  for (const neighbor of tones(page).filter(({ stop }) => stop?.string === 2)) {
    expect(neighbor.tieFrom).toBeUndefined();
    expect(neighbor.tieTo).toBeUndefined();
  }
  return high;
}

function checkReopenedNeighborCandidate(page: Page, destinationFret: number) {
  const attacks = tones(page);
  const other = attacks.filter(({ stop }) => stop?.string === 2);
  expect(other.map(({ stop }) => stop?.fret)).toEqual([1, destinationFret]);
  const [from, to] = other;
  if (!from || !to) throw new Error("Missing both untied tones on string 2.");
  expect(attacks.filter(({ transitionFrom, transitionTo }) => transitionFrom || transitionTo)).toEqual([]);
  expect(
    attacks
      .filter(({ transitionCandidate }) => transitionCandidate)
      .map(({ note, transitionCandidate }) => ({ note, transitionCandidate })),
  ).toEqual([{ note: from.note, transitionCandidate: { note: to.note, ascending: true } }]);
  return to.note;
}

async function answer<T>(response: Response) {
  const { ok, error } = (await response.json()) as { ok?: T; error?: { message: string } };
  if (!ok) throw new Error(error?.message ?? "Missing the session response.");
  return ok;
}

async function choose(window: Window, filename: string, buffer: Buffer) {
  const { page } = window;
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  await chooser.setFiles({ name: filename, mimeType: "application/xml", buffer });
  const review = page.getByRole("region", { name: "Review score import" });
  await review.getByText(filename, { exact: true }).waitFor();
  await window.settle();
  return review;
}

async function approve(window: Window, review: Awaited<ReturnType<typeof choose>>) {
  const accept = review.getByRole("button", { name: "Open imported score", exact: true });
  expect(await accept.count(), (await review.innerText()).trim()).toBe(1);
  const [response] = await Promise.all([
    window.page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/session/import" &&
        response.request().postDataJSON()?.call === "importAccept",
    ),
    accept.click(),
  ]);
  const { page } = await answer<ImportAccepted>(response);
  if (!page) throw new Error("Missing the approved score.");
  await window.settle();
  return page;
}

async function project(window: Window, action: string, activate: () => Promise<void>) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      const request = response.request().postDataJSON();
      return (
        new URL(response.url()).pathname === "/session" && request?.call === "project" && request.action === action
      );
    }),
    activate(),
  ]);
  const result = await answer<ProjectResult>(response);
  await window.settle();
  return result;
}

test("edits and reopens only the indicated tones of reordered cross-bar chords as tied", async () => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page, shortcuts } = window;
  const filename = "tie-chain.musicxml";
  try {
    const original = (await window.change("9")).page;
    const tabs = page.getByRole("tablist", { name: "Open scores", exact: true }).getByRole("tab");
    const buffer = await source();
    const review = await choose(window, filename, buffer);
    await review.getByRole("button", { name: "Decline", exact: true }).click();
    await window.settle();
    expect(await tabs.count()).toBe(1);
    expect(await window.text()).toContain("fret 9");

    const initial = await approve(window, await choose(window, filename, buffer));
    expect(initial.score.session).not.toBe(original.score.session);
    expect(initial.canUndo).toBe(false);
    expect(await tabs.count()).toBe(2);
    const high = checkChain(initial);
    const other = tones(initial).filter(({ stop }) => stop?.string === 2);
    expect(other.map(({ stop }) => stop?.fret)).toEqual([1, 3]);
    const neighbor = (await window.frets()).find(({ text }) => text === "3");
    if (!neighbor) throw new Error("Missing the neighboring TAB fret.");
    const middle = (await window.frets()).find(
      ({ text, x, y }) => text === "0" && Math.abs(x - neighbor.x) < 3 && y < neighbor.y,
    );
    const highHead = (await window.heads())
      .filter(({ x, y }) => Math.abs(x - neighbor.x) < 3 && y < neighbor.y)
      .sort((left, right) => left.y - right.y)[0];
    await window.click(highHead);
    expect(await window.text()).toMatch(/^Bar 2, beat 1, at E5:.*string 1 fret 0/);
    await window.click(middle);
    expect(await window.text()).toMatch(/^Bar 2, beat 1, string 1:.*fret 0/);
    for (const view of ["staff", "tab"] as const) {
      await arcs(window, view).first().waitFor();
      expect(
        await arcs(window, view)
          .first()
          .evaluate((path: SVGPathElement) => path.getTotalLength()),
      ).toBeGreaterThan(0);
    }
    const tie = button(window, "Tie");
    expect(await tie.getAttribute("aria-pressed")).toBe("true");
    const untied = await window.change("t");
    expect(chain(untied.page)[1]).toMatchObject({ note: high[1]?.note, tieFrom: high[0]?.note });
    expect(chain(untied.page)[1]?.tieTo).toBeUndefined();
    expect(await tie.getAttribute("aria-pressed")).toBe("false");
    const retied = await window.change("t");
    expect(checkChain(retied.page)).toEqual(high);

    await window.click(neighbor);
    expect(await window.text()).toMatch(/^Bar 2, beat 1, string 2:.*fret 3/);
    const edited = await window.change("2", "Enter");
    expect(checkChain(edited.page)).toEqual(high);
    expect(tones(edited.page).find(({ note }) => note === other[1]?.note)?.stop).toEqual({ string: 2, fret: 2 });
    const candidate = checkReopenedNeighborCandidate(edited.page, 2);
    expect(tones((await window.change(shortcuts.undo)).page)).toEqual(tones(initial));
    expect(tones((await window.change(shortcuts.redo)).page)).toEqual(tones(edited.page));

    const saved = await project(window, "save", () => button(window, "Save project").click());
    if (saved.kind !== "saved") throw new Error("Missing the saved project.");
    await button(window, /^Project library, Project \d+ · Saved$/).click();
    await project(window, "closeProject", () => button(window, "Close project…").click());

    const fresh = await desk.open({ width: 1440, height: 1000 });
    try {
      await button(fresh, /^Project library,/).click();
      const reopened = await project(fresh, "open", () => button(fresh, `Open Project ${saved.project.id}`).click());
      if (reopened.kind !== "opened") throw new Error("Missing the fresh project.");
      expect(reopened.page.score.session).not.toBe(initial.score.session);
      expect(reopened.page.canUndo).toBe(false);
      checkChain(reopened.page);
      expect(checkReopenedNeighborCandidate(reopened.page, 2)).not.toBe(candidate);
      const previousNames = new Set(tones(edited.page).map(({ note }) => note));
      expect(tones(reopened.page).every(({ note }) => !previousNames.has(note))).toBe(true);
      expect(writtenOccurrences(reopened.page)).toEqual(writtenOccurrences(edited.page));
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("disambiguates the two imported unison heads at the bar 16–17 triplet tie", async () => {
  const window = await desk.open({ width: 1440, height: 1000 });
  const { page } = window;
  try {
    await approve(window, await choose(window, "triplet-tied-unison.musicxml", await unisonSource()));
    const [response] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "read",
      ),
      window.goTo(17),
    ]);
    const result = await answer<Page>(response);
    checkChain(result);
    const start = result.score.measures.findIndex(({ number }) => number === 16);
    const bars = result.score.parts[0]?.staves[0]?.bars;
    if (start < 0 || !bars) throw new Error("Missing the passage at the bar boundary.");
    const written = bars
      .slice(start, start + 2)
      .flatMap((bar) => bar.voices[0]?.cells.filter((cell) => cell.kind === "notes") ?? []);
    expect(written.map(({ onset, value }) => [onset, value])).toEqual(
      ["11/3", "0", "1/3"].map((onset) => [onset, { base: "eighth", dots: 0, tuplet: { actual: 3, normal: 2 } }]),
    );
    const lower = (await window.frets()).find(({ text }) => text === "5");
    if (!lower) throw new Error("Missing the unison on string two.");
    await window.click(lower);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, string 2: E5,.*fret 5/);
    expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe("false");
    const heads = (await window.heads()).filter(({ x, y }) => Math.abs(x - lower.x) < 24 && y < lower.y);
    const unisonHeads = new Map<number, (typeof heads)[number]>();
    for (const head of heads) {
      await window.click(head);
      const selection = (await window.text()).match(/^Bar 17, beat 1, at E5:.*string ([12]) fret/);
      if (selection?.[1]) unisonHeads.set(Number(selection[1]), head);
    }
    expect([...unisonHeads.keys()].sort()).toEqual([1, 2]);
    for (const [string, head] of unisonHeads) {
      await window.click(head);
      expect(await button(window, "Tie").getAttribute("aria-pressed")).toBe(String(string === 1));
      expect(await window.boxes("selection")).toHaveLength(2);
    }
    const tiedHead = unisonHeads.get(1);
    if (!tiedHead) throw new Error("Missing the tied unison head.");
    const starts = await arcs(window, "staff").evaluateAll((paths) =>
      paths.map((element) => {
        const path = element as SVGPathElement;
        return path.getPointAtLength(0).matrixTransform(path.getScreenCTM() ?? undefined).x;
      }),
    );
    expect(starts.some((x) => Math.abs(x - tiedHead.x) < 3)).toBe(true);
    expect(await arcs(window, "tab").count()).toBeGreaterThan(0);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
