import { fileURLToPath } from "node:url";
import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { ImportAccepted, Intent, Page, Submitted } from "../src/session/protocol.ts";
import { Desk, type Window as EditorWindow } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const lengths = ["Whole", "Half", "Quarter", "Eighth", "Sixteenth", "Thirty-second", "Sixty-fourth", "Rest"];
const paletteOf = (window: EditorWindow) => window.page.getByRole("complementary", { name: "Editing palette" });

async function checkWideRhythm(rhythm: Locator) {
  const positions = await Promise.all(
    lengths.map(async (name) => {
      const tool = rhythm.getByRole("button", { name, exact: true });
      expect(await tool.isEnabled(), name).toBe(true);
      return tool.evaluate((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return {
          x,
          y,
          width,
          height,
          hit: element.contains(document.elementFromPoint(x + width / 2, y + height / 2)),
        };
      });
    }),
  );
  expect(new Set(positions.map(({ y }) => Math.round(y))).size, "one row from Whole through Rest").toBe(1);
  const widths = positions.map(({ width }) => width);
  expect(Math.max(...widths) - Math.min(...widths)).toBeLessThanOrEqual(1);
  let right = 0;
  for (const [index, position] of positions.entries()) {
    expect(position.x, lengths[index]).toBeGreaterThanOrEqual(right);
    expect(position.width, lengths[index]).toBeGreaterThanOrEqual(23);
    expect(position.height, lengths[index]).toBeGreaterThanOrEqual(24);
    expect(position.hit, lengths[index]).toBe(true);
    right = position.x + position.width;
  }
  const second = [
    "Dotted",
    "Double-dotted",
    "Triplet",
    "128th",
    "Longer note length",
    "Shorter note length",
    "Tie",
    "Natural",
  ];
  let secondRow: number | undefined;
  for (const [index, name] of second.entries()) {
    const tool = rhythm.getByRole("button", { name, exact: true });
    expect(await tool.isEnabled(), name).toBe(name !== "Tie" && name !== "Natural");
    const box = await tool.boundingBox();
    const above = positions[index];
    if (!box || !above) throw new Error(`Missing rhythm position for ${name}.`);
    expect(box.x, name).toBeCloseTo(above.x);
    expect(box.y, name).toBeGreaterThanOrEqual(above.y + above.height);
    secondRow ??= box.y;
    expect(box.y, name).toBe(secondRow);
  }
  const third = ["Fermata", "Remove tie from previous note"];
  const thirdPositions = await Promise.all(
    third.map(async (name, index) => {
      const tool = rhythm.getByRole("button", { name, exact: true });
      expect(await tool.isDisabled(), name).toBe(true);
      const box = await tool.boundingBox();
      if (!box || positions[index] === undefined || secondRow === undefined)
        throw new Error(`Missing rhythm position for ${name}.`);
      expect(box.x, name).toBeCloseTo(positions[index].x);
      expect(box.y, name).toBeGreaterThanOrEqual(secondRow + box.height);
      return box.y;
    }),
  );
  expect(thirdPositions[0]).toBe(thirdPositions[1]);
}

async function checkFittingControls(palette: Locator) {
  const layout = await palette.evaluate((element) => {
    const intersects = (a: DOMRect, b: DOMRect) =>
      a.left < b.right && a.right > b.left && a.top < b.bottom && a.bottom > b.top;
    const contains = (outer: DOMRect, inner: DOMRect) =>
      inner.left >= outer.left - 1 &&
      inner.right <= outer.right + 1 &&
      inner.top >= outer.top - 1 &&
      inner.bottom <= outer.bottom + 1;
    const panel = element.getBoundingClientRect();
    const items = Array.from(element.querySelectorAll("button"), (button) => ({
      name: button.getAttribute("aria-label"),
      button,
      box: button.getBoundingClientRect(),
    }));
    return {
      outsideOrUndersized: items
        .filter(({ box, button }) => {
          const glyph = button.querySelector("svg")?.getBoundingClientRect();
          return (
            box.width < 23 ||
            box.height < 24 ||
            box.left < panel.left ||
            box.right > panel.left + element.clientWidth ||
            button.scrollWidth > button.clientWidth ||
            (glyph && glyph.width > 0 && !contains(box, glyph))
          );
        })
        .map(({ name }) => name),
      overlaps: items.flatMap(({ name, box }, index) =>
        items
          .slice(index + 1)
          .filter((other) => intersects(box, other.box))
          .map((other) => [name, other.name]),
      ),
      horizontalOverflow: element.scrollWidth - element.clientWidth,
      clippedBelow: element.scrollHeight > element.clientHeight,
      documentOverflow: [
        document.scrollingElement?.scrollWidth !== document.documentElement.clientWidth,
        document.scrollingElement?.scrollHeight !== document.documentElement.clientHeight,
      ],
    };
  });
  expect(layout.outsideOrUndersized).toEqual([]);
  expect(layout.overlaps).toEqual([]);
  expect(layout.horizontalOverflow).toBe(0);
  expect(layout.documentOverflow).toEqual([false, false]);
  return layout;
}

test("the wide duo has eight usable rhythm positions in one row at 125 percent", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    const palette = paletteOf(window);
    expect(await palette.isVisible()).toBe(true);
    expect(await page.getByRole("complementary", { name: "Inspector" }).isVisible()).toBe(true);
    expect(await page.getByRole("navigation", { name: "Score bar map" }).getByRole("rowheader").count()).toBe(2);

    const rhythm = palette.getByRole("group", { name: "Note length", exact: true });
    await checkWideRhythm(rhythm);
    expect(await rhythm.getByRole("button", { name: "Quarter", exact: true }).getAttribute("aria-pressed")).toBe(
      "true",
    );
    expect(await rhythm.getByRole("button", { name: "Eighth", exact: true }).getAttribute("aria-pressed")).toBe(
      "false",
    );
    await window.click((await window.frets())[0]);
    const dynamics = palette.getByRole("group", { name: "Dynamics", exact: true });
    const dynamicNames = [
      "Pianississimo",
      "Pianissimo",
      "Piano",
      "Mezzo-piano",
      "Mezzo-forte",
      "Forte",
      "Fortissimo",
      "Fortississimo",
    ];
    let dynamicRow: number | undefined;
    for (const [index, name] of dynamicNames.entries()) {
      const control = dynamics.getByRole("button", { name, exact: true });
      const rhythmName = lengths[index];
      if (!rhythmName) throw new Error(`Missing reference position for ${name}.`);
      const above = await rhythm.getByRole("button", { name: rhythmName, exact: true }).boundingBox();
      const position = await control.boundingBox();
      if (!above || !position) throw new Error(`Missing palette position for ${name}.`);
      expect(await control.isEnabled(), name).toBe(true);
      expect(position.x, name).toBeCloseTo(above.x);
      expect(position.width, name).toBeCloseTo(above.width);
      expect(position.height, name).toBe(above.height);
      dynamicRow ??= position.y;
      expect(position.y, name).toBe(dynamicRow);
    }
    for (const name of ["Crescendo", "Diminuendo"]) {
      expect(await dynamics.getByRole("button", { name, exact: true }).isDisabled(), name).toBe(true);
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test("the wide palette keeps eight controls beside a classic scrollbar", async () => {
  const window = await desk.open({ width: 1668, height: 600 });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.press(window.shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");
    // Reserve a classic scrollbar on hosts where the default scrollbar overlays the content.
    await page.addStyleTag({
      content: ".editing-palette { scrollbar-gutter: stable } .editing-palette::-webkit-scrollbar { width: 15px }",
    });
    const palette = paletteOf(window);
    const space = await palette.evaluate((element) => ({
      outer: element.getBoundingClientRect().width,
      inner: element.clientWidth,
      verticalOverflow: element.scrollHeight - element.clientHeight,
    }));
    expect(space.outer).toBe(224);
    expect(space.inner).toBe(208);
    expect(space.verticalOverflow).toBeGreaterThan(0);
    await checkWideRhythm(palette.getByRole("group", { name: "Note length", exact: true }));

    const dead = palette.getByRole("button", { name: "Dead note", exact: true });
    await expect.poll(() => dead.isEnabled()).toBe(true);
    await dead.click();
    await window.settle();
    expect(await dead.getAttribute("aria-pressed")).toBe("true");
    await checkFittingControls(palette);
    const help = palette.getByText("Clear Dead note to switch techniques.", { exact: true });
    await help.scrollIntoViewIfNeeded();
    expect(
      await help.evaluate((element) => {
        const panel = element.closest("aside");
        if (!panel) throw new Error("Missing the palette scrollport.");
        const range = document.createRange();
        range.selectNodeContents(element);
        const text = range.getBoundingClientRect();
        const bounds = panel.getBoundingClientRect();
        const left = bounds.x + panel.clientLeft;
        const top = bounds.y + panel.clientTop;
        return (
          text.left >= left &&
          text.right <= left + panel.clientWidth &&
          text.top >= top &&
          text.bottom <= top + panel.clientHeight
        );
      }),
    ).toBe(true);

    const next = palette.getByRole("button", { name: "Next measure", exact: true });
    await next.scrollIntoViewIfNeeded();
    expect(
      await palette.evaluate(({ scrollLeft, scrollWidth, clientWidth }) => [scrollLeft, scrollWidth - clientWidth]),
    ).toEqual([0, 0]);
    await next.click();
    await window.settle();
    expect(await page.getByRole("textbox", { name: "Bar", exact: true }).inputValue()).toBe("2");
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

test.concurrent.each([
  { width: 1440, height: 900 },
  { width: 1280, height: 800 },
  { width: 720, height: 480 },
])("the palette keeps practical controls and stays inside the $width-pixel window", async ({ width, height }) => {
  const window = await desk.open({ width, height });
  const { page } = window;
  try {
    await window.choose("guitarDuo");
    await window.press(window.shortcuts.zoomIn);
    const palette = paletteOf(window);
    if (width === 720) await window.togglePane("Editing palette");
    expect(await window.size()).toBe("125 %");
    expect(await palette.isVisible()).toBe(true);
    const layout = await checkFittingControls(palette);

    const bar = page.getByRole("textbox", { name: "Bar", exact: true });
    const scope = page.getByRole("status", { name: "Bar action scope", exact: true });
    expect(await bar.inputValue()).toBe("1");
    expect(
      await bar.evaluate((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return document.elementFromPoint(x + width / 2, y + height / 2) === element;
      }),
    ).toBe(true);
    expect(await scope.isVisible()).toBe(true);
    expect(await scope.innerText()).toContain("Current bar 1 · All tracks");
    if (width <= 1280) {
      if (width === 720) expect(layout.clippedBelow).toBe(true);
      const last = palette.getByRole("button", { name: "Next measure", exact: true });
      expect(await palette.getByRole("button").last().getAttribute("aria-label")).toBe("Next measure");
      await last.scrollIntoViewIfNeeded();
      if (layout.clippedBelow) expect(await palette.evaluate(({ scrollTop }) => scrollTop)).toBeGreaterThan(0);
      await last.click();
      await window.settle();
      expect(await bar.inputValue()).toBe("2");
      expect(await scope.innerText()).toContain("Current bar 2 · All tracks");
    }
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});

const openingTones = (page: Page) => {
  const cell = page.score.parts[0]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes") throw new Error("Missing the opening chord.");
  return cell.notes;
};

test("the palette clears the lower stroke of the mixed chord and keeps its linked note identity", async () => {
  const window = await desk.open({ width: 1440, height: 900 });
  const { page } = window;
  try {
    const importButton = page.getByRole("button", { name: "Import score…", exact: true });
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), importButton.click()]);
    await chooser.setFiles(
      fileURLToPath(new URL("../../../tests/fixtures/import/articulation/mixed.gp", import.meta.url)),
    );
    const [accepted] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session/import" &&
          response.request().postDataJSON()?.call === "importAccept",
      ),
      page.getByRole("button", { name: "Open imported score", exact: true }).click(),
    ]);
    const { ok: imported } = (await accepted.json()) as { ok?: ImportAccepted };
    if (!imported?.page) throw new Error("Rust did not accept the mixed chord.");
    const source = openingTones(imported.page);
    const [low, high] = source;
    expect(source).toHaveLength(2);
    expect(low).toMatchObject({ stop: { string: 6, fret: 0 }, articulation: "dead" });
    expect(high).toMatchObject({ stop: { string: 1, fret: 0 }, articulation: "heavyAccent" });
    if (!low) throw new Error("Missing the lower tone.");

    await window.settle();
    await window.press(window.shortcuts.zoomIn);
    const palette = paletteOf(window);
    const button = (name: string) => palette.getByRole("button", { name, exact: true });
    const deadTab = page.locator(".drawing svg text").filter({ hasText: /^x$/ });
    const lowerFret = await deadTab.evaluate((element) => {
      if (!(element instanceof SVGTextElement)) throw new Error("Missing the unpitched TAB glyph.");
      const matrix = element.getScreenCTM();
      if (!matrix) throw new Error("Missing TAB coordinates.");
      const start = element.getStartPositionOfChar(0).matrixTransform(matrix);
      const end = element.getEndPositionOfChar(0).matrixTransform(matrix);
      return { x: (start.x + end.x) / 2, y: start.y };
    });
    await window.click((await window.frets()).find(({ x, y }) => Math.abs(x - lowerFret.x) < 3 && y < lowerFret.y));
    expect(await button("Heavy accent").getAttribute("aria-pressed")).toBe("true");
    await window.click(lowerFret);
    expect(await window.text()).toContain("unpitched stroke, string 6 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await button("Dead note").getAttribute("aria-pressed")).toBe("true");
    expect(await button("Dead note").isEnabled()).toBe(true);

    const writes: Intent[] = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname !== "/session") return;
      const body = request.postDataJSON();
      if (body?.call === "submit") writes.push(body.intent);
    });
    expect(await button("Voice 1").getAttribute("aria-current")).toBe("true");
    for (const name of ["Heavy accent", "Lyrics", "Shift slide"]) {
      const control = button(name);
      expect(await control.isDisabled(), name).toBe(true);
      await control.evaluate((element: HTMLButtonElement) => element.click());
    }
    expect(await button("Voice 2").isEnabled()).toBe(true);
    expect(await button("Voice 2").getAttribute("aria-description")).toContain("Create an empty voice");
    await button("Staff input").focus();
    await window.press("Shift+Tab");
    expect(await button("Voice 4").evaluate((element) => element.matches(":focus-visible"))).toBe(true);
    await window.press("Shift+Tab", "Shift+Tab");
    expect(await button("Voice 2").evaluate((element) => element.matches(":focus-visible"))).toBe(true);
    await button("TAB input").focus();
    for (const name of [
      "Clef",
      "Key signature",
      "Time signature",
      "Repeat start",
      "Repeat end",
      "Alternate ending",
      "Whole",
    ]) {
      await window.press("Tab");
      expect(await button(name).evaluate((element) => element.matches(":focus-visible")), name).toBe(true);
    }
    expect(writes).toEqual([]);
    expect(await window.text()).toContain("unpitched stroke, string 6 fret 0");
    expect(await window.boxes("selection")).toHaveLength(2);

    const [answer] = await Promise.all([
      page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
      ),
      button("Dead note").press("Space"),
    ]);
    const { ok: cleared } = (await answer.json()) as { ok?: Submitted };
    if (!cleared) throw new Error("Rust did not answer the technique edit.");
    await window.settle();
    expect(cleared.reply.result).toBe("done");
    expect(writes).toEqual([
      expect.objectContaining({
        session: imported.page.score.session,
        expected: imported.page.score.revision,
        action: {
          do: "edit",
          edits: [{ do: "setArticulation", note: low.note, articulation: "dead", enabled: false }],
        },
      }),
    ]);
    expect(openingTones(cleared.page)).toEqual([{ ...low, articulation: undefined }, high]);
    expect(await window.text()).toContain("string 6 fret 0");
    expect(await deadTab.count()).toBe(0);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await window.hasFocus()).toBe(true);
    const undone = await window.change(window.shortcuts.undo);
    expect(openingTones(undone.page)).toEqual(source);
    expect(await deadTab.count()).toBe(1);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
