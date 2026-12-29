import { createHash, randomUUID } from "node:crypto";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { crc32 } from "node:zlib";
import type { TransitionKind } from "@too-loud/notation-adapter";
import type { Response } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Preview } from "../src/playback/player.ts";
import type { PracticeScope } from "../src/playback/practice.ts";
import type {
  ImportAccepted,
  ImportStatus,
  Page,
  ProjectResult,
  SavedVersionComparison,
  Submitted,
} from "../src/session/protocol.ts";
import { Desk, type Window } from "./chrome.ts";

let desk: Desk;
let library: string;
const previousLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  library = await mkdtemp(join(tmpdir(), "too-loud-import-connected-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = library;
  desk = await Desk.start();
});

afterAll(async () => {
  try {
    await desk?.end();
  } finally {
    if (previousLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = previousLibrary;
    if (library) await rm(library, { force: true, recursive: true });
  }
});

const viewport = { width: 1440, height: 1000 };
const offline = { url: "/test/chrome/offline-transport.ts", type: "module" };
const fixtures = new URL("../../../tests/fixtures/import/transitions/", import.meta.url);
const fixture = (name: string) => readFile(new URL(name, fixtures));
const button = (window: Window, name: string | RegExp) => window.page.getByRole("button", { name, exact: true });
const review = (window: Window) => window.page.getByRole("region", { name: "Review score import" });
const tabs = (window: Window) => window.page.getByRole("tablist", { name: "Open scores" }).getByRole("tab");
const selected = (window: Window) => tabs(window).and(window.page.locator('[aria-selected="true"]'));
const marks = (window: Window) => window.page.locator(".drawing svg g[data-transition]");
const operation = () => randomUUID().replaceAll("-", "");

function occurrences(page: Page) {
  const bars = page.score.parts[0]?.staves[0]?.bars ?? [];
  return bars.flatMap(({ voices }, index) =>
    (voices[0]?.cells ?? []).flatMap((cell) =>
      cell.kind === "notes"
        ? cell.notes.map((tone) => ({
            bar: page.score.measures[index]?.number,
            onset: cell.onset,
            value: cell.value,
            event: cell.event,
            tone,
          }))
        : [],
    ),
  );
}

function toneAt(page: Page, bar: number, onset: string, string: number) {
  const found = occurrences(page).find(
    (row) => row.bar === bar && row.onset === onset && row.tone.stop?.string === string,
  );
  if (!found) throw new Error(`Missing bar ${bar}, onset ${onset}, string ${string}.`);
  return found.tone;
}

function unchangedNotes(page: Page) {
  return occurrences(page).map(
    ({ tone: { transitionFrom: _from, transitionTo: _to, vibrato: _width, ...tone }, ...row }) => ({ ...row, tone }),
  );
}

function checkLinks(page: Page, links: readonly [from: string, to: string, kind: TransitionKind][]) {
  const notes = occurrences(page).map(({ tone }) => tone);
  const outgoing = new Map(links.map(([from, to, kind]) => [from, { note: to, kind }]));
  const incoming = new Map(links.map(([from, to, kind]) => [to, { note: from, kind }]));
  expect(new Set(notes.map(({ note }) => note)).size).toBe(notes.length);
  for (const { note, transitionFrom, transitionTo } of notes) {
    expect(transitionFrom).toEqual(incoming.get(note));
    expect(transitionTo).toEqual(outgoing.get(note));
  }
}

async function answer<T>(response: { json(): Promise<unknown> }) {
  const reply = (await response.json()) as { ok: T } | { error: { message: string } };
  if ("error" in reply) throw new Error(reply.error.message);
  return reply.ok;
}

function responseFor(window: Window, call: string, action?: string) {
  const path = call.startsWith("import") ? "/session/import" : "/session";
  return window.page.waitForResponse((response) => {
    if (new URL(response.url()).pathname !== path) return false;
    const request = response.request().postDataJSON();
    return request?.call === call && (action === undefined || request.action === action);
  });
}

async function act<T>(window: Window, call: string, activate: () => Promise<unknown>, action?: string) {
  const [response] = await Promise.all([responseFor(window, call, action), activate()]);
  const result = await answer<T>(response);
  await window.settle();
  return { result, request: response.request() };
}

async function inspect(window: Window, name: string, buffer: Buffer, editable = true, combined = false) {
  const { page } = window;
  const startReply = responseFor(window, "importStart");
  const ready = page.waitForResponse(async (response) => {
    if (new URL(response.url()).pathname !== "/session/import") return false;
    if (response.request().postDataJSON()?.call !== "importStatus") return false;
    const { ok } = (await response.json()) as { ok?: ImportStatus };
    return ok?.state === "review" && ok.report.source.displayName === name;
  });
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(window, "Import score…").click()]);
  const [start, status] = await Promise.all([
    startReply,
    ready,
    chooser.setFiles({ name, mimeType: "application/zip", buffer }),
  ]);
  await review(window).getByText(name, { exact: true }).waitFor();
  await window.settle();
  const { token } = await answer<{ token: string }>(start);
  const result = await answer<ImportStatus>(status);
  if (result.state !== "review") throw new Error("Missing import review.");
  const { report } = result;
  expect(report, JSON.stringify(report)).toMatchObject({
    editable,
    source: {
      format: "gp7",
      version: "7.2",
      displayName: name,
      contentId: `sha256:${createHash("sha256").update(buffer).digest("hex")}`,
    },
    ...(editable && { fatal: 0 }),
  });
  expect(
    report.capabilities.filter((claim) => /^(gpWrittenTransitions|gpWrittenVibrato)$/u.test(claim)).sort(),
  ).toEqual(editable ? ["gpWrittenTransitions", ...(combined ? ["gpWrittenVibrato"] : [])] : []);
  expect(
    report.diagnostics.filter(({ code }) => /^gp(?:Transition|Vibrato)Preview$/u.test(code)).map(({ code }) => code),
  ).toEqual(editable ? ["gpTransitionPreview", ...(combined ? ["gpVibratoPreview"] : [])] : []);
  expect(
    await review(window)
      .getByText(/Only Shift slide picks it again/u)
      .count(),
  ).toBe(Number(editable));
  expect(
    await review(window)
      .getByText(/Written vibrato is preserved/u)
      .count(),
  ).toBe(Number(combined));
  expect(await button(window, "Open imported score").count()).toBe(Number(editable));
  return { report, token, start: start.request().postDataJSON() as object, client: await clientOf(start.request()) };
}

async function clientOf(request: ReturnType<Response["request"]>) {
  const client = await request.headerValue("x-client");
  if (!client) throw new Error("Missing the mounted window's Host client.");
  return client;
}

async function send(window: Window, client: string, call: string, data: object) {
  const path = call.startsWith("import") ? "/session/import" : "/session";
  return window.page.request.post(new URL(path, window.page.url()).href, {
    headers: { "x-client": client },
    data: { ...data, call },
  });
}

async function decline(window: Window, token: string) {
  const { result, request } = await act<null>(window, "importCancel", () => button(window, "Decline").click());
  expect(result).toBeNull();
  expect(request.postDataJSON()).toEqual({ call: "importCancel", token });
  await review(window).waitFor({ state: "hidden" });
}

async function approve(window: Window, token: string) {
  const { result, request } = await act<ImportAccepted>(window, "importAccept", () =>
    button(window, "Open imported score").click(),
  );
  if (!result.page) throw new Error("Missing the approved score.");
  const decision = request.postDataJSON() as { call: string; token: string; operation: string };
  expect(decision.token).toBe(token);
  expect(result.receipt).toEqual({ token, operation: decision.operation, session: result.page.score.session });
  expect(result.page).toMatchObject({ canUndo: false, canRedo: false, constantQuarterTempo: "120" });
  expect(await selected(window).getAttribute("data-document")).toBe(result.page.score.session);
  return { page: result.page, decision, receipt: result.receipt };
}

async function edit(window: Window, label: string) {
  const { result } = await act<Submitted>(window, "submit", () => button(window, label).click());
  expect(result.reply.result).toBe("done");
  return result.page;
}

async function history(window: Window, key: string, expected: Page) {
  const changed = await window.change(key);
  expect(changed.reply.result).toBe("done");
  expect(occurrences(changed.page)).toEqual(occurrences(expected));
  return changed.page;
}

async function drawing(window: Window, kind: TransitionKind, direction = "up", continuation?: "incoming" | "outgoing") {
  const side = continuation ? `[data-continuation="${continuation}"]` : ":not([data-continuation])";
  const link = marks(window).and(
    window.page.locator(`[data-transition="${kind}"][data-direction="${direction}"]${side}`),
  );
  await expect.poll(() => link.count()).toBe(2);
  for (const view of ["staff", "tab"]) {
    const group = link.and(window.page.locator(`[data-view="${view}"]`));
    expect(
      await group
        .locator("path")
        .first()
        .evaluate((path: SVGPathElement) => path.getTotalLength()),
    ).toBeGreaterThan(0);
    expect(await group.locator("text").allTextContents()).toEqual(
      continuation ? [] : kind === "hammerOn" ? ["H"] : kind === "pullOff" ? ["P"] : [],
    );
  }
  return link;
}

async function preview(window: Window, client: string, page: Page, rate: number, practice?: PracticeScope) {
  return answer<Preview>(
    await send(window, client, "preview", {
      session: page.score.session,
      revision: page.score.revision,
      rate,
      practice,
    }),
  );
}

async function save(window: Window) {
  const { result } = await act<ProjectResult>(window, "project", () => button(window, "Save project").click(), "save");
  if (result.kind !== "saved") throw new Error("Missing saved project.");
  return result;
}

async function libraryPanel(window: Window) {
  const toggle = button(window, /^Project library,/u);
  if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
}

async function closeProject(window: Window) {
  await libraryPanel(window);
  const { result } = await act<ProjectResult>(
    window,
    "project",
    () => button(window, "Close project…").click(),
    "closeProject",
  );
  expect(result.kind).toBe("closed");
}

async function reopen(fresh: Window, projectId: string, original: Page) {
  await libraryPanel(fresh);
  const { result, request } = await act<ProjectResult>(
    fresh,
    "project",
    () => button(fresh, `Open Project ${projectId}`).click(),
    "open",
  );
  if (result.kind !== "opened") throw new Error("Missing reopened project.");
  expect(result.page.score.session).not.toBe(original.score.session);
  expect(result.page).toMatchObject({ canUndo: false, canRedo: false });
  const obsolete = new Set(occurrences(original).map(({ tone }) => tone.note));
  expect(occurrences(result.page).every(({ tone }) => !obsolete.has(tone.note))).toBe(true);
  return { page: result.page, client: await clientOf(request) };
}

/** Render the window's transport against unmodified Host plans, using an offline clock. */
async function measureAudio(
  window: Window,
  plans: readonly { readonly plan: Preview; readonly scope?: PracticeScope; readonly muted?: boolean }[],
  until: number,
  ranges: readonly (readonly [number, number])[],
) {
  await window.page.addScriptTag(offline);
  await window.page.waitForFunction(() => typeof globalThis.window.offlineTransportFor === "function");
  return window.page.evaluate(
    async ({ plans, until, ranges }) => {
      const rate = plans[0]?.plan.rate;
      if (!rate) throw new Error("Missing Host plan.");
      const lead = Math.ceil(0.03 * rate);
      const tracks = await Promise.all(
        plans.map(async ({ plan, scope, muted }) => {
          const context = new OfflineAudioContext(1, lead + Math.round(until * rate), rate);
          const mix = muted
            ? new Map(plan.holds.map(({ part }) => [part, { muted: true, solo: false, volume: 100, pan: 0 }]))
            : undefined;
          const transport = globalThis.window.offlineTransportFor(context, plan, 1, scope !== undefined, 1, mix, scope);
          try {
            transport.update();
            const updates = Array.from({ length: Math.floor(until / 0.065) }, (_, index) =>
              context.suspend((index + 1) * 0.065).then(() => {
                transport.update();
                return context.resume();
              }),
            );
            const [audio] = await Promise.all([context.startRendering(), ...updates]);
            return audio.getChannelData(0);
          } finally {
            transport.dispose();
          }
        }),
      );
      return tracks.map((samples) => ({
        quietLead: samples.subarray(0, lead).every((sample) => sample === 0),
        ranges: ranges.map(([from, to]) => {
          const start = lead + Math.round(from * rate);
          const end = lead + Math.round(to * rate);
          let energy = 0;
          let delta = 0;
          const crossings: number[] = [];
          for (let frame = start; frame < end; frame += 1) {
            const left = Number(samples[frame - 1]);
            const right = Number(samples[frame]);
            energy += right ** 2;
            delta += (right - Number(tracks[0]?.[frame])) ** 2;
            if (left <= 0 && right > 0) crossings.push(frame - 1 - left / (right - left));
          }
          return {
            rms: Math.sqrt(energy / (end - start)),
            difference: Math.sqrt(delta / (end - start)),
            frequency:
              crossings.length > 1
                ? ((crossings.length - 1) * rate) / (Number(crossings.at(-1)) - Number(crossings[0]))
                : 0,
          };
        }),
      }));
    },
    { plans, until, ranges },
  );
}

/** Add fifteen fully written rest bars on either side of the exercise and place the unison on arrival. */
function paddedUnison(original: Buffer) {
  const name = "Content/score.gpif";
  const local = original.indexOf(name) - 30;
  const central = original.lastIndexOf(name) - 46;
  const directory = original.length - 22;
  expect(original.readUInt32LE(local)).toBe(0x04034b50);
  expect(original.readUInt16LE(local + 8)).toBe(0); // stored
  expect(original.readUInt32LE(central)).toBe(0x02014b50);
  expect(original.readUInt32LE(directory)).toBe(0x06054b50);
  const start = local + 30 + original.readUInt16LE(local + 26) + original.readUInt16LE(local + 28);
  const end = start + original.readUInt32LE(local + 18);
  expect(original.readUInt32LE(directory + 16)).toBe(end); // the final local entry
  const ids = Array.from({ length: 30 }, (_, index) => index + 2);
  const masters = ids.map(
    (id) =>
      `<MasterBar><Key><AccidentalCount>1</AccidentalCount><Mode>Major</Mode></Key><Time>4/4</Time><Bars>${id}</Bars></MasterBar>`,
  );
  const xml = original
    .subarray(start, end)
    .toString("utf8")
    .replace("<MasterBars>", `<MasterBars>${masters.slice(0, 15).join("")}`)
    .replace("</MasterBars>", `${masters.slice(15).join("")}</MasterBars>`)
    .replace(
      "</Bars><Voices>",
      `${ids.map((id) => `<Bar id="${id}"><Clef>G2</Clef><Voices>${id} -1 -1 -1</Voices></Bar>`).join("")}</Bars><Voices>`,
    )
    .replace(
      "</Voices><Beats>",
      `${ids.map((id) => `<Voice id="${id}"><Beats>0 1 2 5</Beats></Voice>`).join("")}</Voices><Beats>`,
    )
    .replace("<Notes>4 0</Notes>", "<Notes>0</Notes>")
    .replace("<Notes>1</Notes>", "<Notes>1 4</Notes>")
    .replace(/<Note id="4">.*?<\/Note>/u, (note) =>
      note
        .replace("<Fret>5</Fret>", "<Fret>8</Fret>")
        .replace("<Number>64</Number>", "<Number>67</Number>")
        .replaceAll("<Step>E</Step>", "<Step>G</Step>"),
    );
  const payload = Buffer.from(xml);
  const zip = Buffer.concat([original.subarray(0, start), payload, original.subarray(end)]);
  const shift = payload.length - (end - start);
  const crc = crc32(payload);
  zip.writeUInt32LE(crc, local + 14);
  zip.writeUInt32LE(payload.length, local + 18);
  zip.writeUInt32LE(payload.length, local + 22);
  zip.writeUInt32LE(crc, central + shift + 16);
  zip.writeUInt32LE(payload.length, central + shift + 20);
  zip.writeUInt32LE(payload.length, central + shift + 24);
  zip.writeUInt32LE(end + shift, directory + shift + 16);
  expect(
    Buffer.byteLength(
      JSON.stringify({ call: "importChunk", token: "x".repeat(128), offset: 0, data: zip.toString("base64") }),
    ),
  ).toBeLessThan(96 * 1024);
  return zip;
}

test("reviews, cancels and approves a cross-bar GP7 slide before comparing and reopening its edit", async () => {
  const window = await desk.open(viewport);
  try {
    const scratch = (await window.change("9")).page;
    const buffer = await fixture("cross-bar.gp");
    const cancelled = await inspect(window, "cross-bar.gp", buffer);
    expect(await selected(window).getAttribute("data-document")).toBe(scratch.score.session);
    await decline(window, cancelled.token);
    expect(await tabs(window).count()).toBe(1);
    expect(await window.text()).toContain("string 1 fret 9");

    const invalid = await inspect(window, "skipped-rest.gp", await fixture("skipped-rest.gp"), false);
    expect(invalid.report.diagnostics).toContainEqual(
      expect.objectContaining({ code: "gpSlide", reviewOnlyCause: true }),
    );
    const refused = await send(window, invalid.client, "importAccept", {
      token: invalid.token,
      operation: operation(),
    });
    expect(await refused.json()).toMatchObject({ error: { reason: "importNotEditable" } });
    await decline(window, invalid.token);
    expect(await tabs(window).count()).toBe(1);
    expect(await window.text()).toContain("string 1 fret 9");

    const current = await inspect(window, "cross-bar.gp", buffer);
    expect(current.token).not.toBe(cancelled.token);
    const stale = await send(window, current.client, "importStart", cancelled.start);
    expect(await stale.json()).toMatchObject({ error: { reason: "staleImport" } });
    const staleToken = await send(window, current.client, "importAccept", {
      token: cancelled.token,
      operation: operation(),
    });
    expect(await staleToken.json()).toMatchObject({ error: { reason: "staleImport" } });
    const { page: opening, decision, receipt } = await approve(window, current.token);
    expect(await selected(window).getAttribute("title")).toBe("cross-bar.gp");
    expect(await tabs(window).count()).toBe(2);
    const from = toneAt(opening, 1, "3", 1);
    const to = toneAt(opening, 2, "0", 1);
    expect([from.stop?.fret, to.stop?.fret]).toEqual([0, 3]);
    checkLinks(opening, [[from.note, to.note, "shiftSlide"]]);
    await drawing(window, "shiftSlide");
    const before = await save(window);

    await window.click(await window.headOf("0"));
    expect(await window.text()).toMatch(/^Bar 1, beat 4, at E5:.*string 1 fret 0/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    const edited = await edit(window, "Legato slide");
    checkLinks(edited, [[from.note, to.note, "legatoSlide"]]);
    expect(unchangedNotes(edited)).toEqual(unchangedNotes(opening));
    await drawing(window, "legatoSlide");
    const undone = await history(window, window.shortcuts.undo, opening);
    expect(undone).toMatchObject({ canUndo: false, canRedo: true });
    const redone = await history(window, window.shortcuts.redo, edited);
    expect(redone).toMatchObject({ canUndo: true, canRedo: false });
    const replay = await answer<ImportAccepted>(await send(window, current.client, "importAccept", decision));
    expect(replay.receipt).toEqual(receipt);
    expect(replay.page?.score).toMatchObject({ session: redone.score.session, revision: redone.score.revision });
    if (!replay.page) throw new Error("Missing the unchanged current score on approval replay.");
    checkLinks(replay.page, [[from.note, to.note, "legatoSlide"]]);
    expect(await tabs(window).count()).toBe(2);
    const after = await save(window);
    expect(after.project.id).toBe(before.project.id);
    await closeProject(window);
    expect(await selected(window).getAttribute("data-document")).toBe(scratch.score.session);
    expect(await window.text()).toContain("string 1 fret 9");

    const fresh = await desk.open(viewport);
    try {
      const restored = await reopen(fresh, after.project.id, opening);
      expect(restored.client).not.toBe(current.client);
      const freshFrom = toneAt(restored.page, 1, "3", 1);
      const freshTo = toneAt(restored.page, 2, "0", 1);
      checkLinks(restored.page, [[freshFrom.note, freshTo.note, "legatoSlide"]]);
      await drawing(fresh, "legatoSlide");
      const { holds } = await preview(fresh, restored.client, restored.page, 48_000);
      expect(holds.map(({ part: _part, ...hold }) => hold)).toEqual([
        { key: 64, velocity: 80, start: 72_000, end: 96_000, transition: { kind: "legatoSlide", to: 1 } },
        { key: 67, velocity: 80, start: 96_000, end: 120_000 },
      ]);
      await libraryPanel(fresh);
      await act(fresh, "project", () => button(fresh, "Saved versions").click(), "listVersions");
      await fresh.page.getByRole("combobox", { name: "Before", exact: true }).selectOption(before.version);
      await fresh.page.getByRole("combobox", { name: "After", exact: true }).selectOption(after.version);
      const { result: comparison } = await act<SavedVersionComparison>(
        fresh,
        "project",
        () => button(fresh, "Compare Saves").click(),
        "compareVersions",
      );
      expect(comparison).toMatchObject({
        unchanged: false,
        notes: { added: 0, removed: 0, changed: 0 },
        events: { added: 0, removed: 0, changed: 0 },
        transitions: { added: 0, removed: 0, changed: 1, sample: [{ before: "shiftSlide", after: "legatoSlide" }] },
      });
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("draws and sounds the five mixed attacks, picking again only at the bar line", async () => {
  const window = await desk.open(viewport);
  try {
    const { token, client } = await inspect(window, "mixed-chain.gp", await fixture("mixed-chain.gp"));
    const { page } = await approve(window, token);
    const expected = [
      [1, "2", 7, 71],
      [1, "3", 0, 64],
      [2, "0", 3, 67],
      [2, "1", 5, 69],
      [2, "2", 7, 71],
    ];
    const written = occurrences(page);
    expect(written.map(({ bar, onset, tone }) => [bar, onset, tone.stop?.fret, tone.midi])).toEqual(expected);
    expect(written.every(({ tone }) => tone.stop?.string === 1)).toBe(true);
    const kinds = ["pullOff", "shiftSlide", "legatoSlide", "hammerOn"] as const;
    checkLinks(
      page,
      kinds.map((kind, index) => [String(written[index]?.tone.note), String(written[index + 1]?.tone.note), kind]),
    );
    for (const kind of kinds) await drawing(window, kind, kind === "pullOff" ? "down" : "up");
    expect(await marks(window).count()).toBe(8);

    const joins = [1.5, 2, 2.5, 3];
    const settledPitches = [1.15, 1.65, 2.15, 2.65, 3.15];
    for (const rate of [44_100, 48_000]) {
      const plan = await preview(window, client, page, rate);
      expect(plan.bars).toEqual([
        { number: 1, start: 0, end: 2 * rate },
        { number: 2, start: 2 * rate, end: 4 * rate },
      ]);
      expect(plan.holds).toEqual(
        [71, 64, 67, 69, 71].map((key, index) => ({
          part: page.score.parts[0]?.part,
          key,
          velocity: 80,
          start: (1 + index / 2) * rate,
          end: (1.5 + index / 2) * rate,
          ...(kinds[index] && { transition: { kind: kinds[index], to: index + 1 } }),
        })),
      );
      const [audio] = await measureAudio(window, [{ plan }], 3.65, [
        ...joins.flatMap(
          (join) =>
            [
              [join - 0.034, join - 0.019],
              [join - 0.002, join + 0.001],
              [join + 0.004, join + 0.016],
              [join + 0.1, join + 0.12],
            ] as const,
        ),
        ...settledPitches.map((time) => [time, time + 0.027] as const),
        [1.93, 1.95],
        [2.43, 2.45],
        [0.85, 0.99],
        [3.51, 3.63],
      ]);
      if (!audio) throw new Error("Missing render of the Host plan.");
      expect(audio.quietLead).toBe(true);
      const [pull, shift, legato, hammer] = joins.map((_, index) => {
        const [before, joint, attack, sustain] = audio.ranges.slice(4 * index, 4 * index + 4);
        if (!before || !joint || !attack || !sustain) throw new Error("Missing a join measurement.");
        return { joint: joint.rms / before.rms, attack: attack.rms / sustain.rms };
      });
      expect(shift?.joint).toBeLessThan(0.5);
      expect(shift?.attack).toBeGreaterThan(1.6);
      for (const joined of [pull, legato, hammer]) {
        expect(joined?.joint).toBeGreaterThan(0.7);
        expect(joined?.attack).toBeLessThan(1.2);
      }
      const pitches = audio.ranges.slice(16, 23).map(({ frequency }) => frequency);
      // Literal frequencies for B4, E4, G4, A4, B4 and each glide midpoint.
      [493.883, 329.628, 391.995, 440, 493.883, 359.461, 415.305].forEach((frequency, index) => {
        expect(Math.abs(Number(pitches[index]) - frequency)).toBeLessThan(2);
      });
      expect(audio.ranges.slice(23).map(({ rms }) => rms)).toEqual([0, 0]);
      console.info(`Imported GP7 chain at ${rate} Hz ${JSON.stringify({ pull, shift, legato, hammer, pitches })}`);
    }
    const scope = { startBar: 1, throughBar: 1, percent: 100 } as const;
    const clipped = await preview(window, client, page, 48_000, scope);
    expect(clipped.practice).toMatchObject(scope);
    const [loop] = await measureAudio(window, [{ plan: clipped, scope }], 3.25, [
      [1.75, 1.8],
      [2, 2.15],
      [2.3, 2.45],
      [3.1, 3.15],
    ]);
    if (!loop) throw new Error("Missing render of the scoped Host plan.");
    const [beforeWrap, wrap, gap, nextPass] = loop.ranges.map(({ rms }) => rms);
    expect(beforeWrap).toBeGreaterThan(0.01);
    expect(wrap).toBe(0);
    expect(gap).toBe(0);
    expect(nextPass).toBeGreaterThan(0.01);
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("edits an imported unison's two strings independently and reopens both techniques", async () => {
  const window = await desk.open(viewport);
  try {
    const name = "sibling-vibrato.gp";
    const { token, client } = await inspect(window, name, await fixture(name), true, true);
    const { page: opening } = await approve(window, token);
    const first = toneAt(opening, 1, "3", 1);
    const sibling = toneAt(opening, 1, "3", 2);
    const target = toneAt(opening, 2, "0", 1);
    expect([first.midi, sibling.midi, target.midi]).toEqual([64, 64, 67]);
    expect([first.vibrato, sibling.vibrato, target.vibrato]).toEqual([undefined, "wide", undefined]);
    checkLinks(opening, [[first.note, target.note, "shiftSlide"]]);
    await drawing(window, "shiftSlide");
    const widePlans = await Promise.all([44_100, 48_000].map((rate) => preview(window, client, opening, rate)));

    await window.click((await window.frets()).find(({ text }) => text === "5"));
    expect(await window.text()).toMatch(/^Bar 1, beat 4, string 2: E5,.*fret 5/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("false");
    expect(await button(window, "Wide vibrato").getAttribute("aria-pressed")).toBe("true");
    const slight = await edit(window, "Slight vibrato");
    checkLinks(slight, [[first.note, target.note, "shiftSlide"]]);
    expect(toneAt(slight, 1, "3", 2).vibrato).toBe("slight");
    expect(unchangedNotes(slight)).toEqual(unchangedNotes(opening));
    for (const widePlan of widePlans) {
      const { rate } = widePlan;
      const slightPlan = await preview(window, client, slight, rate);
      const plain = { part: opening.score.parts[0]?.part, velocity: 80 };
      const asHold = (key: number, start: number, end: number) => ({
        ...plain,
        key,
        start: start * rate,
        end: end * rate,
      });
      const targetIndex = widePlan.holds.findIndex(({ key }) => key === 67);
      expect(targetIndex).toBe(2);
      expect(widePlan.holds).toHaveLength(3);
      expect(widePlan.holds).toContainEqual({ ...asHold(64, 1.5, 2), transition: { kind: "shiftSlide", to: 2 } });
      const modulated = widePlan.holds.findIndex(({ vibrato }) => vibrato === "wide");
      expect(widePlan.holds[modulated]).toEqual({ ...asHold(64, 1.5, 2), vibrato: "wide" });
      expect(widePlan.holds[targetIndex]).toEqual(asHold(67, 2, 2.5));
      expect(slightPlan.holds).toEqual(
        widePlan.holds.map((hold, index) => (index === modulated ? { ...hold, vibrato: "slight" } : hold)),
      );

      const [wide, narrow, muted] = await measureAudio(
        window,
        [{ plan: widePlan }, { plan: slightPlan }, { plan: slightPlan, muted: true }],
        2.65,
        [
          [1.64, 1.8],
          [2.02, 2.3],
          [2.51, 2.63],
        ],
      );
      expect(wide?.ranges[0]?.rms).toBeGreaterThan(0.01);
      expect(narrow?.ranges[0]?.rms).toBeGreaterThan(0.01);
      expect(narrow?.ranges[0]?.difference).toBeGreaterThan(0.005);
      expect(narrow?.ranges[1]?.difference).toBeLessThan(0.000001);
      expect(narrow?.ranges[2]?.rms).toBe(0);
      expect(muted?.ranges.map(({ rms }) => rms)).toEqual([0, 0, 0]);
      console.info(
        `Imported GP7 unison at ${rate} Hz ${JSON.stringify({ wide: wide?.ranges, slight: narrow?.ranges, muted: muted?.ranges })}`,
      );
    }
    // The muted render and the mounted mix control both exercise the existing route.
    const mute = button(window, /^Mute track 1 \(/u);
    await mute.click();
    expect(await mute.getAttribute("aria-pressed")).toBe("true");
    await mute.click();
    expect(await mute.getAttribute("aria-pressed")).toBe("false");

    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await window.text()).toMatch(/^Bar 1, beat 4, string 1: E5,.*fret 0/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("true");
    expect(await button(window, "Slight vibrato").getAttribute("aria-pressed")).toBe("false");
    const legato = await edit(window, "Legato slide");
    expect(unchangedNotes(legato)).toEqual(unchangedNotes(opening));
    expect(toneAt(legato, 1, "3", 2).vibrato).toBe("slight");
    checkLinks(legato, [[first.note, target.note, "legatoSlide"]]);
    await history(window, window.shortcuts.undo, slight);
    const old = await history(window, window.shortcuts.undo, opening);
    expect(old.canUndo).toBe(false);
    await history(window, window.shortcuts.redo, slight);
    const edited = await history(window, window.shortcuts.redo, legato);
    expect(edited.canRedo).toBe(false);
    const saved = await save(window);
    const before = await preview(window, client, edited, 48_000);
    await closeProject(window);

    const fresh = await desk.open(viewport);
    try {
      const reopened = await reopen(fresh, saved.project.id, opening);
      const newFirst = toneAt(reopened.page, 1, "3", 1);
      const newTarget = toneAt(reopened.page, 2, "0", 1);
      expect(toneAt(reopened.page, 1, "3", 2)).toMatchObject({
        midi: 64,
        stop: { string: 2, fret: 5 },
        vibrato: "slight",
      });
      checkLinks(reopened.page, [[newFirst.note, newTarget.note, "legatoSlide"]]);
      await drawing(fresh, "legatoSlide");
      await expect
        .poll(() =>
          fresh.page
            .locator(".drawing svg text")
            .filter({ hasText: /^\uEAB2+$/u })
            .count(),
        )
        .toBeGreaterThan(0);
      const after = await preview(fresh, reopened.client, reopened.page, 48_000);
      expect(after.holds.map(({ part: _part, ...hold }) => hold)).toEqual(
        before.holds.map(({ part: _part, ...hold }) => hold),
      );
      expect(fresh.complaints).toEqual([]);
    } finally {
      await fresh.page.close();
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});

test("uses the true destination unison when the imported link crosses from bar 16 to 17", async () => {
  const window = await desk.open(viewport);
  try {
    const name = "bar-16-unison.gp";
    const { token } = await inspect(window, name, paddedUnison(await fixture("sibling-vibrato.gp")), true, true);
    const { page: opening } = await approve(window, token);
    expect(opening.score.measureCount).toBe(32);
    expect(opening.score.measures.at(-1)?.number).toBe(16);
    const from = toneAt(opening, 16, "3", 1);
    expect(from.transitionTo).toMatchObject({ kind: "shiftSlide", ascending: true });
    const to = from.transitionTo?.note;
    const outgoing = await drawing(window, "shiftSlide", "up", "outgoing");
    expect(
      await outgoing.evaluateAll((marks) => marks.every((mark) => getComputedStyle(mark).pointerEvents === "none")),
    ).toBe(true);

    await window.goTo(16);
    await window.press("End");
    expect(await window.text()).toMatch(/^Bar 16, beat 4,/u);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    expect(await window.text()).toMatch(/^Bar 16, beat 4, string 1:.*fret 0/u);
    expect(await button(window, "Shift slide").getAttribute("aria-pressed")).toBe("true");
    const edited = await edit(window, "Legato slide");
    expect(toneAt(edited, 16, "3", 1).transitionTo).toEqual({ note: to, kind: "legatoSlide", ascending: true });
    await drawing(window, "legatoSlide", "up", "outgoing");
    await window.press("ArrowRight");
    expect(await window.text()).toMatch(/^Bar 17, beat 1,/u);

    const { result: remote } = await act<Page>(window, "read", () => window.goTo(32));
    expect(remote.score.measures.map(({ number }) => number)).toEqual(
      Array.from({ length: 16 }, (_, index) => 17 + index),
    );
    const actual = toneAt(remote, 17, "0", 1);
    const neighbor = toneAt(remote, 17, "0", 2);
    expect(actual).toMatchObject({
      note: to,
      midi: 67,
      stop: { string: 1, fret: 3 },
      transitionFrom: { note: from.note, kind: "legatoSlide", ascending: true },
    });
    expect(neighbor).toMatchObject({ midi: 67, stop: { string: 2, fret: 8 }, vibrato: "wide" });
    expect(neighbor.transitionFrom).toBeUndefined();
    await window.goTo(17);
    const incoming = await drawing(window, "legatoSlide", "up", "incoming");
    expect(await marks(window).count()).toBe(2);
    const fret = (await window.frets()).find(({ text }) => text === "3");
    const sibling = (await window.frets()).find(({ text }) => text === "8");
    if (!fret || !sibling) throw new Error("Missing the unison's two frets.");
    const tabInk = await incoming.and(window.page.locator('[data-view="tab"]')).locator("path").boundingBox();
    if (!tabInk) throw new Error("Missing incoming TAB geometry.");
    expect(tabInk.y + tabInk.height).toBeLessThan(sibling.y);
    expect(Math.abs(tabInk.y + tabInk.height / 2 - fret.y)).toBeLessThan(
      Math.abs(tabInk.y + tabInk.height / 2 - sibling.y),
    );
    await window.click(sibling);
    expect(await window.text()).toMatch(/^Bar 17, beat 1, string 2: G5,.*fret 8/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button(window, "Wide vibrato").getAttribute("aria-pressed")).toBe("true");
    const heads = (await window.heads()).filter(({ x, y }) => Math.abs(x - fret.x) < 24 && y < fret.y);
    const byString = new Map<number, (typeof heads)[number]>();
    for (const head of heads) {
      await window.click(head);
      const match = (await window.text()).match(/^Bar 17, beat 1, at G5:.*string ([12]) fret/u);
      if (match?.[1]) byString.set(Number(match[1]), head);
    }
    expect([...byString.keys()].sort()).toEqual([1, 2]);
    const staffInk = await incoming
      .and(window.page.locator('[data-view="staff"]'))
      .locator("path")
      .evaluate((path: SVGPathElement) => {
        const shaft = path.getAttribute("d")?.match(/^M\S+ \S+ L(\S+) (\S+)/u);
        if (!shaft) throw new Error("Missing the staff slide shaft.");
        return new DOMPoint(Number(shaft[1]), Number(shaft[2])).matrixTransform(path.getScreenCTM() ?? undefined).x;
      });
    expect(Math.abs(staffInk - Number(byString.get(1)?.x))).toBeLessThan(3);
    expect(Math.abs(staffInk - Number(byString.get(2)?.x))).toBeGreaterThan(3);
    await window.click(byString.get(1));
    expect(await window.text()).toMatch(/^Bar 17, beat 1, at G5:.*string 1 fret 3/u);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button(window, "Wide vibrato").getAttribute("aria-pressed")).toBe("false");
    expect(window.complaints).toEqual([]);
  } finally {
    await window.page.close();
  }
});
