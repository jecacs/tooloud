import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { type Browser, chromium } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import { afterAll, beforeAll, expect, test } from "vitest";
import { isBrowserComplaint, registerPageComplaints } from "./chrome-complaints.ts";

const fixture = `
import { createElement, useState } from "react";
import { createRoot } from "react-dom/client";
import "/src/styles.css";
import "/src/workspace/frame.css";
import { DocumentTabs } from "/src/workspace/DocumentTabs.tsx";

function Example() {
  const count = Number(new URL(location.href).searchParams.get("count"));
  const [items, setItems] = useState(Array.from({ length: count }, (_, index) => ({
    id: String(index),
    title: index === 0 || index === 1 ? "Guitar" : "Étude — لحن " + index,
    dirty: index === 1,
  })));
  const [active, setActive] = useState(items[0].id);
  const [log, setLog] = useState([]);
  const record = (action) => setLog((value) => [...value, action]);
  return createElement("div", {},
    createElement("section", { className: "document-strip" },
      createElement(DocumentTabs, {
        items, active, disabled: false,
        onSelect: (id) => { setActive(id); record(["select", id]); },
        onNew: () => record(["new"]),
        onClose: (id) => record(["close", id]),
        onCloseAll: () => record(["closeAll"]),
        onSave: (id) => record(["save", id]),
        onMove: (id, before) => {
          const moved = items.find((item) => item.id === id);
          const remaining = items.filter((item) => item.id !== id);
          const index = before === null ? remaining.length : remaining.findIndex((item) => item.id === before);
          remaining.splice(index, 0, moved);
          setItems(remaining);
          record(["move", id, before]);
        },
      }),
      createElement("label", {}, "Examples", createElement("select", {}, createElement("option", {}, "Guitar"))),
    ),
    createElement("main", { className: "sheet", tabIndex: 0 }, "Score"),
    createElement("output", {}, JSON.stringify(log)),
  );
}

createRoot(document.getElementById("root")).render(createElement(Example));
`;
const entry = "virtual:document-tabs-view";
const root = fileURLToPath(new URL("..", import.meta.url));
let server: ViteDevServer;
let browser: Browser;
let cache: string;

beforeAll(async () => {
  cache = await mkdtemp(join(tmpdir(), "too-loud-strip-vite-"));
  server = await createServer({
    root,
    cacheDir: cache,
    configFile: false,
    appType: "custom",
    server: { host: "127.0.0.1", port: 0 },
    plugins: [
      {
        name: "test-document-tabs",
        resolveId: (id) => (id === entry ? `\0${entry}` : undefined),
        load: (id) => (id === `\0${entry}` ? fixture : undefined),
        configureServer(vite) {
          vite.middlewares.use("/test-tabs", (_request, response) => {
            response.setHeader("Content-Type", "text/html");
            response.end(
              `<!doctype html><meta charset="utf-8"><link rel="icon" href="/src-tauri/icons/icon.svg"><div id="root"></div><script type="module" src="/@id/${entry}"></script>`,
            );
          });
        },
      },
    ],
  });
  await server.listen();
  browser = await chromium.launch({ channel: "chrome" });
});

afterAll(async () => {
  await browser?.close();
  await server?.close();
  if (cache) await rm(cache, { force: true, recursive: true });
});

async function open(count: number, width: number) {
  const page = await browser.newPage({ viewport: { width, height: 480 } });
  const url = new URL(`/test-tabs?count=${count}`, server.resolvedUrls?.local[0]);
  const complaints: string[] = [];
  const sources: string[] = [];
  registerPageComplaints(page, complaints, undefined, sources);
  page.on("pageerror", (error) => {
    complaints.push(String(error));
    sources.push(error.stack ?? page.url());
  });
  page.on("console", (message) => {
    if (isBrowserComplaint(message)) {
      complaints.push(message.text());
      const { url, lineNumber, columnNumber } = message.location();
      sources.push(url ? `${url}:${lineNumber}:${columnNumber}` : page.url());
    }
  });
  await page.goto(url.href);
  await page.getByRole("tablist", { name: "Open scores" }).waitFor();
  return page;
}

test("keyboard and pointer actions target stable sessions and restore focus", async () => {
  const page = await open(3, 720);
  const one = page.locator('[data-document="0"]');
  const two = page.locator('[data-document="1"]');
  expect(await page.getByRole("tab", { name: "Guitar", exact: true }).count()).toBe(2);
  expect(await one.getAttribute("aria-current")).toBe("page");
  expect(await two.getAttribute("aria-description")).toBe("Unsaved changes");
  await one.focus();
  await page.keyboard.press("ArrowRight");
  expect(await two.getAttribute("aria-current")).toBe("page");
  expect(await two.evaluate((tab) => tab === document.activeElement)).toBe(true);
  await page.keyboard.press("Tab");
  expect(await page.getByRole("button", { name: "New score" }).evaluate((el) => el === document.activeElement)).toBe(
    true,
  );
  await page.keyboard.press("Tab");
  expect(
    await page.getByRole("combobox", { name: "Examples", exact: true }).evaluate((el) => el === document.activeElement),
  ).toBe(true);
  await two.focus();
  await page.keyboard.press("Shift+F10");
  expect(await page.getByRole("menuitem", { name: "Save" }).evaluate((el) => el === document.activeElement)).toBe(true);
  await page.keyboard.press("Escape");
  expect(await page.getByRole("menu").count()).toBe(0);
  expect(await two.evaluate((el) => el === document.activeElement)).toBe(true);
  await page.locator(".sheet").focus();
  await one.click({ button: "right", position: { x: 10, y: 10 } });
  await page.getByRole("menuitem", { name: "Save" }).click();
  expect(await page.locator(".sheet").evaluate((el) => el === document.activeElement)).toBe(true);
  await one.hover({ position: { x: 10, y: 10 } });
  await one.locator("..").getByRole("button", { name: "Close Guitar" }).click();
  await two.focus();
  await page.keyboard.press("Shift+F10");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  expect(await page.locator("output").textContent()).toBe('[["select","1"],["save","0"],["close","0"],["closeAll"]]');
  await page.close();
});

test("dozens of scores scroll to both ends without changing the selection", async () => {
  const page = await open(40, 720);
  const first = page.locator('[data-document="0"]');
  const last = page.locator('[data-document="39"]');
  const scrollport = page.getByRole("tablist", { name: "Open scores" });
  const earlier = page.getByRole("button", { name: "Earlier tabs" });
  const later = page.getByRole("button", { name: "Later tabs" });
  await later.click();
  expect(await scrollport.evaluate((list) => list.scrollLeft)).toBeGreaterThan(0);
  expect(await page.locator("output").textContent()).toBe("[]");
  await earlier.click();
  expect(await scrollport.evaluate((list) => list.scrollLeft)).toBe(0);
  await first.focus();
  await page.keyboard.press("End");
  const visible = () =>
    last.evaluate((tab) => {
      const area = tab.closest('[role="tablist"]')?.getBoundingClientRect();
      const bounds = tab.getBoundingClientRect();
      return area && bounds.left >= area.left - 1 && bounds.right <= area.right + 1;
    });
  await expect.poll(visible).toBe(true);
  expect(await later.isDisabled()).toBe(true);
  await page.setViewportSize({ width: 400, height: 480 });
  await expect.poll(visible).toBe(true);
  expect(await last.getAttribute("aria-current")).toBe("page");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(400);
  await page.keyboard.press("Home");
  expect(await scrollport.evaluate((list) => list.scrollLeft)).toBe(0);
  expect(await earlier.isDisabled()).toBe(true);
  await page.close();
});

test("a tab menu closes when the list scrolls past its anchor", async () => {
  const page = await open(40, 720);
  const first = page.locator('[data-document="0"]');
  const list = page.getByRole("tablist", { name: "Open scores" });
  const menu = page.getByRole("menu", { name: "Score tab actions" });
  const sheet = page.locator(".sheet");

  await first.focus();
  await page.keyboard.press("Shift+F10");
  await menu.waitFor();
  // Revealing the selected tab can leave a scroll notification queued before the menu opens.
  await list.dispatchEvent("scroll");
  expect(await menu.isVisible()).toBe(true);
  await page.keyboard.press("Escape");
  expect(await menu.count()).toBe(0);
  expect(await first.evaluate((tab) => tab === document.activeElement)).toBe(true);

  await sheet.focus();
  await first.click({ button: "right", position: { x: 10, y: 10 } });
  await menu.waitFor();
  const shifted = await first.evaluate(async (tab) => {
    const viewport = tab.closest('[role="tablist"]');
    if (!viewport) throw new Error("tab scrollport unavailable");
    const { left, top, width } = tab.getBoundingClientRect();
    const scrolled = new Promise((resolve) => viewport.addEventListener("scroll", resolve, { once: true }));
    viewport.scrollLeft = width * 2;
    await scrolled;
    const occupant = document.elementFromPoint(left + 10, top + 10)?.closest("[data-document]");
    return { offset: viewport.scrollLeft, tabAtOrigin: occupant?.getAttribute("data-document") };
  });
  expect(shifted.offset).toBeGreaterThan(0);
  expect(shifted.tabAtOrigin).toBe("2");
  await expect.poll(() => menu.count(), { timeout: 2000 }).toBe(0);
  expect(await sheet.evaluate((el) => el === document.activeElement)).toBe(true);
  expect(await list.evaluate((viewport) => viewport.scrollLeft)).toBe(shifted.offset);
  expect(await first.getAttribute("aria-current")).toBe("page");
  await page.keyboard.press("Enter");
  expect(await page.locator("output").textContent()).toBe("[]");

  await page.locator('[data-document="2"]').click({ button: "right", position: { x: 10, y: 10 } });
  const save = await menu.getByRole("menuitem", { name: "Save" }).elementHandle();
  await list.evaluate((viewport, item) => {
    if (!(item instanceof HTMLButtonElement)) throw new Error("Save action unavailable");
    viewport.scrollLeft += 112;
    item.click();
  }, save);
  expect(await menu.count()).toBe(0);
  expect(await page.locator("output").textContent()).toBe("[]");
  await page.close();
});

test("a captured drag reorders without selecting, while cancellation commits nothing", async () => {
  const page = await open(3, 720);
  const tabs = page.getByRole("tab");
  const [first, second, third] = await Promise.all([0, 1, 2].map((index) => tabs.nth(index).boundingBox()));
  if (!first || !second || !third) throw new Error("tab geometry unavailable");
  await page.mouse.move(second.x + 12, second.y + 10);
  await page.mouse.down();
  await page.mouse.move(first.x + 6, first.y + 10, { steps: 4 });
  await page.mouse.up();
  expect(await tabs.evaluateAll((elements) => elements.map((tab) => tab.getAttribute("data-document")))).toEqual([
    "1",
    "0",
    "2",
  ]);
  const moved = page.locator('[data-document="1"]');
  await moved.evaluate((tab) =>
    tab.addEventListener(
      "pointerdown",
      (event) => {
        if (event instanceof PointerEvent) tab.setAttribute("data-pointer", String(event.pointerId));
      },
      { once: true },
    ),
  );
  await page.mouse.move(first.x + 12, first.y + 10);
  await page.mouse.down();
  await page.mouse.move(third.x + 6, third.y + 10, { steps: 4 });
  const pointer = Number(await moved.getAttribute("data-pointer"));
  await moved.dispatchEvent("pointercancel", { pointerId: pointer, bubbles: true });
  await page.mouse.up();
  expect(await page.locator("[data-dragging]").count()).toBe(0);
  expect(await page.locator("output").textContent()).toBe('[["move","1","0"]]');
  await page.mouse.click(third.x + 12, third.y + 10);
  expect(await page.locator("output").textContent()).toBe('[["move","1","0"],["select","2"]]');
  await page.close();
});
