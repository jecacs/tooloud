import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium, type Locator, type Page } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ProjectResult } from "../src/session/protocol.ts";
import { openWindow, type Window } from "./chrome.ts";

const marker = "data-native-overlay-scrollbars";
const sheetName = ".window > main > .sheet";
const paletteName = ".window > .editing-palette";
const portNames = `${sheetName}, ${paletteName}`;
const fixture = fileURLToPath(new URL("../../../tests/fixtures/import/guitar.musicxml", import.meta.url));

let server: ViteDevServer;
let browser: Browser;
let libraryPath: string | undefined;
const priorLibrary = process.env.TOO_LOUD_PREVIEW_LIBRARY;

beforeAll(async () => {
  libraryPath = await mkdtemp(join(tmpdir(), "too-loud-overlay-scrollbars-"));
  process.env.TOO_LOUD_PREVIEW_LIBRARY = libraryPath;
  const root = fileURLToPath(new URL("..", import.meta.url));
  server = await createServer({ root, server: { port: 5300, strictPort: false }, logLevel: "error" });
  await server.listen();
  // Playwright's headless default hides horizontal scrollbars even on an overflowing box.
  browser = await chromium.launch({ channel: "chrome", ignoreDefaultArgs: ["--hide-scrollbars"] });
});

afterAll(async () => {
  try {
    try {
      await browser?.close();
    } finally {
      await server?.close();
    }
  } finally {
    if (priorLibrary === undefined) delete process.env.TOO_LOUD_PREVIEW_LIBRARY;
    else process.env.TOO_LOUD_PREVIEW_LIBRARY = priorLibrary;
    if (libraryPath) await rm(libraryPath, { recursive: true, force: true });
  }
});

const button = (page: Page | Locator, name: string | RegExp) => page.getByRole("button", { name, exact: true });
const hasFocus = (control: Locator) => control.evaluate((element) => element === document.activeElement);

async function openReview(page: Page) {
  const review = page.getByRole("region", { name: "Review score import", exact: true });
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button(page, "Import score…").click()]);
  await chooser.setFiles(fixture);
  await button(review, "Open imported score").waitFor();
  await expect.poll(() => hasFocus(button(review, "Decline"))).toBe(true);
  return review;
}

async function save(window: Window) {
  const [response] = await Promise.all([
    window.page.waitForResponse((response) => {
      if (new URL(response.url()).pathname !== "/session") return false;
      const body = response.request().postDataJSON();
      return body?.call === "project" && body.action === "save";
    }),
    button(window.page, "Save project").click(),
  ]);
  const { ok } = (await response.json()) as { ok?: ProjectResult };
  if (ok?.kind !== "saved") throw new Error("Missing Save receipt.");
  await window.settle();
  return ok;
}

function scrollport(port: Locator) {
  return port.evaluate((element: HTMLElement) => {
    const style = getComputedStyle(element);
    const borders = parseFloat(style.borderLeftWidth) + parseFloat(style.borderRightWidth);
    return {
      bar: style.scrollbarWidth,
      width: element.clientWidth,
      gutter: element.offsetWidth - borders - element.clientWidth,
      range: element.scrollHeight - element.clientHeight,
      offsets: [element.scrollLeft, element.scrollTop],
      overflow: [style.overflowX, style.overflowY],
    };
  });
}

async function coverPoint(port: Locator, panelSelector: string) {
  const point = await port.evaluate((element, selector) => {
    const panel = document.querySelector(selector);
    if (!panel) throw new Error("Missing the covering panel.");
    const underlay = element.getBoundingClientRect();
    const foreground = panel.getBoundingClientRect();
    const x = underlay.right - 7;
    const top = Math.max(underlay.top, foreground.top);
    const bottom = Math.min(underlay.bottom, foreground.bottom, innerHeight);
    const y = (top + bottom) / 2;
    return { x, y, height: bottom - top, hit: panel.contains(document.elementFromPoint(x, y)) };
  }, panelSelector);
  expect(point.height, panelSelector).toBeGreaterThan(16);
  expect(point.hit, panelSelector).toBe(true);
  return point;
}

function surfaceGutters(page: Page, width: number) {
  return page.addStyleTag({
    content: `
      :is(${portNames}) { scrollbar-gutter: stable }
      :is(${portNames})::-webkit-scrollbar { width: ${width}px; height: ${width}px }
    `,
  });
}

function removeStyle(style: Awaited<ReturnType<Page["addStyleTag"]>>) {
  return style.evaluate((node) => {
    node.parentNode?.removeChild(node);
  });
}

async function observe(page: Page) {
  const url = new URL("/src/workspace/overlay-scrollbars.ts", page.url()).href;
  // Evaluate the expression in the browser so Vitest leaves the import to Vite's client.
  const module = await page.evaluateHandle<typeof import("../src/workspace/overlay-scrollbars.ts")>(
    `import(${JSON.stringify(url)})`,
  );
  try {
    return await module.evaluateHandle(({ observeOverlayScrollbars }) => {
      const existing = new Set(document.querySelectorAll("*"));
      const stop = observeOverlayScrollbars(document.documentElement);
      const added = [...document.querySelectorAll("*")].filter(
        (element): element is HTMLElement =>
          element instanceof HTMLElement && !existing.has(element) && getComputedStyle(element).overflow === "scroll",
      );
      const [probe] = added;
      if (added.length !== 1 || !probe) {
        stop();
        throw new Error(`Expected one newly installed scrollbar measurement box. Found ${added.length}.`);
      }
      probe.setAttribute("data-test-scrollbar-probe", "");
      return { probe, stop };
    });
  } finally {
    await module.dispose();
  }
}

type Observation = Awaited<ReturnType<typeof observe>>;

async function mode(observation: Observation, root: Locator, width: number, height: number) {
  const geometry = await observation.evaluate(
    ({ probe }, { width, height }) => {
      probe.style.setProperty("--test-scrollbar-width", `${width}px`);
      probe.style.setProperty("--test-scrollbar-height", `${height}px`);
      return {
        outer: [probe.offsetWidth, probe.offsetHeight] as const,
        client: [probe.clientWidth, probe.clientHeight],
        content: [probe.scrollWidth, probe.scrollHeight],
      };
    },
    { width, height },
  );
  expect(geometry.outer[0]).toBeGreaterThan(0);
  expect(geometry.outer[1]).toBeGreaterThan(0);
  expect(geometry.client).toEqual([geometry.outer[0] - width, geometry.outer[1] - height]);
  expect(geometry.content[0]).toBeGreaterThan(geometry.outer[0]);
  expect(geometry.content[1]).toBeGreaterThan(geometry.outer[1]);
  const markerValue = width === 0 && height === 0 ? "" : null;
  await expect.poll(() => root.getAttribute(marker)).toBe(markerValue);
  return geometry;
}

async function endObservation(window: Window, observation: Observation, root: Locator) {
  try {
    await observation.evaluate(({ stop }) => stop());
    await window.settle();
    expect(await observation.evaluate(({ probe }) => probe.isConnected)).toBe(false);
    expect(await root.getAttribute(marker)).toBeNull();
  } finally {
    await observation.dispose();
  }
}

async function exerciseForegroundScroll(
  page: Page,
  panel: Locator,
  underlay: Locator,
  selector: string,
  focus: Locator,
) {
  await focus.evaluate((element) => element.focus({ preventScroll: true }));
  await panel.evaluate((element) => {
    element.scrollTop = 0;
  });
  const range = await panel.evaluate((element) => element.scrollHeight - element.clientHeight);
  expect(range).toBeGreaterThan(0);
  const { x, y } = await coverPoint(underlay, selector);
  await page.mouse.move(x, y);
  await page.mouse.wheel(0, 80);
  const top = () => panel.evaluate((element) => element.scrollTop);
  await expect.poll(top).toBeGreaterThan(0);
  await page.keyboard.press("Home");
  await expect.poll(top).toBe(0);
  expect(await hasFocus(focus)).toBe(true);
}

test("covering panels suppress only measured overlay scrollbars and restore each underlay independently", async () => {
  const address = server.resolvedUrls?.local[0];
  if (!address) throw new Error("Missing the test window address.");
  const window = await openWindow(browser, address, { width: 1360, height: 520 });
  const { page } = window;
  try {
    const root = page.locator("html");
    const sheet = page.locator(sheetName);
    const palette = page.locator(paletteName);
    const library = page.getByRole("region", { name: "Project library", exact: true });
    const libraryTrigger = button(page, /^Project library,/u);
    const scrollports = () => Promise.all([scrollport(sheet), scrollport(palette)]);
    const bars = async () => (await scrollports()).map(({ bar }) => bar);
    const selected = page
      .getByRole("tablist", { name: "Open scores", exact: true })
      .getByRole("tab", { selected: true });

    await sheet.focus();
    await window.change("0", "Enter");
    const first = await save(window);
    await window.click((await window.frets()).find(({ text }) => text === "0"));
    await window.change("2", "Enter");
    const latest = await save(window);
    expect(latest.project.id).toBe(first.project.id);
    expect(latest.version).not.toBe(first.version);
    await window.press(window.shortcuts.zoomIn);
    const setOffsets = async () => {
      await window.settle();
      await sheet.evaluate((element) => {
        element.scrollTop = 24;
      });
      await palette.evaluate((element) => {
        element.scrollTop = 60;
      });
    };
    await setOffsets();
    const original = await scrollports();
    expect(original.map(({ offsets }) => offsets)).toEqual([
      [0, 24],
      [0, 60],
    ]);
    expect(original.every(({ range }) => range > 60)).toBe(true);
    const expectOffsets = async () => {
      const current = await scrollports();
      expect(current.map(({ offsets }) => offsets)).toEqual([
        [0, 24],
        [0, 60],
      ]);
      expect(current.map(({ overflow }) => overflow)).toEqual([
        ["auto", "auto"],
        ["auto", "auto"],
      ]);
    };
    const caret = await window.text();
    const document = await selected.getAttribute("data-document");
    const savedLabel = await libraryTrigger.getAttribute("aria-label");
    const writes: unknown[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit" || (body?.call === "project" && body.action === "save")) writes.push(body);
    });

    expect(await root.getAttribute(marker)).toBeNull();
    expect(await bars()).toEqual(["auto", "auto"]);
    const classic = await surfaceGutters(page, 15);
    await setOffsets();
    const classicBefore = await scrollports();
    expect(classicBefore.every(({ gutter }) => gutter > 0)).toBe(true);
    await libraryTrigger.click();
    await library.getByRole("heading", { name: "Project library", exact: true }).waitFor();
    let review = await openReview(page);
    const classicCovered = await scrollports();
    expect(classicCovered.map(({ bar, width, gutter }) => [bar, width, gutter])).toEqual(
      classicBefore.map(({ width, gutter }) => ["auto", width, gutter]),
    );
    await expectOffsets();
    await coverPoint(sheet, ".import-review");
    await coverPoint(palette, ".project-panel");
    await removeStyle(classic);
    expect(await bars()).toEqual(["auto", "auto"]);

    // Match the fixture's real gutter geometry to the observer's overlay mode.
    await surfaceGutters(page, 0);
    await setOffsets();
    const overlayBefore = await scrollports();
    expect(overlayBefore.map(({ gutter }) => gutter)).toEqual([0, 0]);
    const widths = overlayBefore.map(({ width }) => width);
    await page.addStyleTag({
      content: `
        [data-test-scrollbar-probe]::-webkit-scrollbar {
          width: var(--test-scrollbar-width, 0px);
          height: var(--test-scrollbar-height, 0px);
        }
      `,
    });
    const observation = await observe(page);
    const overlay = await mode(observation, root, 0, 0);
    expect(await bars()).toEqual(["none", "none"]);
    expect((await scrollports()).map(({ width }) => width)).toEqual(widths);

    for (const [width, height] of [
      [14, 0],
      [0, 11],
      [14, 11],
    ] as const) {
      const reserved = await mode(observation, root, width, height);
      expect(reserved.outer).toEqual(overlay.outer);
      expect(reserved.content).toEqual(overlay.content);
      expect(await bars()).toEqual(["auto", "auto"]);
      expect(await library.isVisible()).toBe(true);
      expect(await review.isVisible()).toBe(true);
      if (width > 0 && height > 0) {
        const restoredClassic = await surfaceGutters(page, 15);
        expect((await scrollports()).map(({ bar, width, gutter }) => [bar, width, gutter])).toEqual(
          classicCovered.map(({ bar, width, gutter }) => [bar, width, gutter]),
        );
        await removeStyle(restoredClassic);
        await setOffsets();
      }
      console.info("Reserved scrollbar box", { width, height, ...reserved });
      await mode(observation, root, 0, 0);
      expect(await bars()).toEqual(["none", "none"]);
      await expectOffsets();
    }
    const hiddenProbe = await observation.evaluate(({ probe }) => {
      probe.style.display = "none";
      return [probe.offsetWidth, probe.offsetHeight, probe.clientWidth, probe.clientHeight];
    });
    expect(hiddenProbe).toEqual([0, 0, 0, 0]);
    await expect.poll(() => root.getAttribute(marker)).toBeNull();
    expect(await bars()).toEqual(["auto", "auto"]);
    await observation.evaluate(({ probe }) => probe.style.removeProperty("display"));
    await mode(observation, root, 0, 0);
    expect(await bars()).toEqual(["none", "none"]);
    console.info("Measured overlay and classic scrollports", { overlay, overlayBefore, classicBefore, classicCovered });

    // The short import fixture needs a smaller panel to exercise its actual scrollport.
    const shortReview = await page.addStyleTag({ content: ".import-review { max-height: 96px }" });
    await exerciseForegroundScroll(page, review, sheet, ".import-review", button(review, "Decline"));
    expect((await scrollport(review)).bar).toBe("auto");
    await removeStyle(shortReview);
    await window.press("Escape");
    await review.waitFor({ state: "hidden" });
    expect(await hasFocus(sheet)).toBe(true);
    expect(await bars()).toEqual(["auto", "none"]);

    const historyOpener = button(library, "Saved versions");
    await historyOpener.click();
    const history = library.getByRole("region", { name: "Saved versions", exact: true });
    await history.getByRole("combobox", { name: "Before", exact: true }).selectOption(first.version);
    await history.getByRole("combobox", { name: "After", exact: true }).selectOption(latest.version);
    await button(history, "Compare Saves").press("Enter");
    const details = history.getByRole("table", { name: "Notes detail" });
    await details.waitFor();
    expect(await details.innerText()).toMatch(/String 1, fret 0[\s\S]*String 1, fret 2/u);
    expect((await scrollport(library)).bar).toBe("auto");
    expect(await bars()).toEqual(["auto", "none"]);
    await exerciseForegroundScroll(page, library, palette, ".project-panel", library);
    await expectOffsets();
    await window.press("Escape");
    await history.waitFor({ state: "hidden" });
    expect(await hasFocus(historyOpener)).toBe(true);
    await coverPoint(palette, ".project-panel");
    expect(await bars()).toEqual(["auto", "none"]);

    review = await openReview(page);
    expect(await bars()).toEqual(["none", "none"]);
    await button(library, "Hide project library").press("Escape");
    await library.waitFor({ state: "hidden" });
    expect(await hasFocus(libraryTrigger)).toBe(true);
    expect(await review.isVisible()).toBe(true);
    expect(await bars()).toEqual(["none", "auto"]);
    await expectOffsets();
    await endObservation(window, observation, root);
    expect(await review.isVisible()).toBe(true);
    expect(await bars()).toEqual(["auto", "auto"]);

    const reopened = await observe(page);
    try {
      await mode(reopened, root, 0, 0);
      expect(await bars()).toEqual(["none", "auto"]);
      await button(review, "Decline").press("Escape");
      await review.waitFor({ state: "hidden" });
      expect(await bars()).toEqual(["auto", "auto"]);
      expect(await hasFocus(sheet)).toBe(true);
      expect(await window.text()).toBe(caret);
      expect(await selected.getAttribute("data-document")).toBe(document);
      expect(await libraryTrigger.getAttribute("aria-label")).toBe(savedLabel);
      await expectOffsets();
      expect(writes).toEqual([]);

      await window.choose("guitarDuo");
      expect(await selected.getAttribute("data-document")).not.toBe(document);
      expect(await root.getAttribute(marker)).toBe("");
      expect(await bars()).toEqual(["auto", "auto"]);
      const newReview = await openReview(page);
      await coverPoint(sheet, ".import-review");
      expect(await bars()).toEqual(["none", "auto"]);
      await button(newReview, "Decline").press("Escape");
      expect(await bars()).toEqual(["auto", "auto"]);
      expect(await hasFocus(sheet)).toBe(true);
    } finally {
      await endObservation(window, reopened, root);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
