import type { Locator } from "playwright-core";
import { afterAll, beforeAll, expect, test } from "vitest";
import type { Page } from "../src/session/protocol.ts";
import { Desk } from "./chrome.ts";

let desk: Desk;
beforeAll(async () => {
  desk = await Desk.start();
});
afterAll(() => desk?.end());

const focused = (control: Locator) => control.evaluate((element) => element === document.activeElement);
const fact = (panel: Locator, label: string) => panel.getByText(label, { exact: true }).locator("..");

function firstTone(page: Page, track: number) {
  const cell = page.score.parts[track - 1]?.staves[0]?.bars[0]?.voices[0]?.cells[0];
  if (cell?.kind !== "notes" || cell.notes.length !== 1 || !cell.notes[0]) {
    throw new Error(`Track ${track} should open with one tone`);
  }
  return cell.notes[0];
}

test("the inspector opens Track at the right and follows a linked edit through both pages", async () => {
  const window = await desk.open({ width: 1668, height: 1014, scale: 2 });
  const { page, shortcuts } = window;
  try {
    await window.choose("guitarDuo");
    await window.press(shortcuts.zoomIn);
    expect(await window.size()).toBe("125 %");

    const inspector = page.getByRole("complementary", { name: "Inspector" });
    const tabs = inspector.getByRole("tablist", { name: "Inspector pages" });
    const song = tabs.getByRole("tab", { name: "Song", exact: true });
    const track = tabs.getByRole("tab", { name: "Track", exact: true });
    const songPanel = inspector.getByRole("tabpanel", { name: "Song", exact: true });
    const trackPanel = inspector.getByRole("tabpanel", { name: "Track", exact: true });
    expect(await tabs.getByRole("tab").first().getAttribute("id")).toBe(await song.getAttribute("id"));
    const [bar, left, right] = await Promise.all([tabs.boundingBox(), song.boundingBox(), track.boundingBox()]);
    if (!bar || !left || !right) throw new Error("Both inspector tabs must be visible");
    expect(Math.abs(left.x - bar.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(right.x + right.width - (bar.x + bar.width))).toBeLessThanOrEqual(1);
    expect(Math.abs(left.width - right.width)).toBeLessThanOrEqual(1);
    expect(right.x - (left.x + left.width)).toBeGreaterThanOrEqual(-1);
    expect(right.x - (left.x + left.width)).toBeLessThanOrEqual(1);
    expect(await track.getAttribute("aria-selected")).toBe("true");
    expect(await song.getAttribute("tabindex")).toBe("-1");
    expect(await songPanel.count()).toBe(0);

    let submits = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/session" && request.postDataJSON()?.call === "submit") submits++;
    });
    const value = (panel: Locator, label: string) => fact(panel, label).locator("dd").innerText();
    await track.focus();
    await window.press("Home");
    expect(await focused(song)).toBe(true);
    expect(await song.getAttribute("aria-selected")).toBe("true");
    expect(await trackPanel.count()).toBe(0);
    expect(await value(songPanel, "Project")).toBe("Unsaved score");
    expect(await value(songPanel, "Tracks")).toBe("2");
    expect(await value(songPanel, "Length")).toBe("20 bars");
    expect(await value(songPanel, "Active track")).toBe("Guitar 1");
    expect(await value(songPanel, "Meter")).toBe("4/4");
    expect(await value(songPanel, "Notation")).toBe("TAB");
    expect(await value(songPanel, "Playback tempo")).toBe("♩ = 120");
    expect(
      await fact(songPanel, "Playback tempo")
        .getByText("Playback tempo", { exact: true })
        .evaluate((label) => {
          const range = document.createRange();
          range.selectNodeContents(label);
          return range.getClientRects().length;
        }),
    ).toBe(1);

    await window.press("End");
    expect(await focused(track)).toBe(true);
    expect(await track.getAttribute("aria-selected")).toBe("true");
    expect(await song.getAttribute("tabindex")).toBe("-1");
    expect(submits).toBe(0);

    const selectTrack = async (number: number) => {
      const button = trackPanel.getByRole("button", { name: `Select track ${number}` });
      await button.click();
      await window.settle();
      expect(await button.getAttribute("aria-pressed")).toBe("true");
      expect(await window.hasFocus()).toBe(true);
    };
    await selectTrack(2);
    await window.click((await window.frets())[0]);
    const initial = await window.change("2", "Enter");
    const edited = firstTone(initial.page, 2);
    expect(edited).toMatchObject({ midi: 66, stop: { string: 1, fret: 2 } });
    expect(firstTone(initial.page, 1)).toMatchObject({ midi: 64, stop: { string: 1, fret: 0 } });
    expect(await value(trackPanel, "At caret")).toBe("Selected note");
    expect(await value(trackPanel, "Written")).toBe("F♯5");
    expect(await value(trackPanel, "Sounding")).toBe("F♯4");
    const tuning = trackPanel.getByRole("list", { name: "Open string pitches" });
    expect(await tuning.getByRole("listitem").count()).toBe(6);
    const marker = tuning.getByText("Selected fret", { exact: true });
    expect(await marker.locator("..").textContent()).toBe("Selected fret 2");

    const caret = await window.text();
    const selection = await window.boxes("selection");
    expect(selection).toHaveLength(2);
    await song.click();
    await window.settle();
    expect(await value(songPanel, "Active track")).toBe("Guitar 2");
    expect(await value(songPanel, "Revision")).toBe(initial.page.score.revision);
    expect(await window.text()).toBe(caret);
    await window.press("ArrowRight");
    expect(await focused(track)).toBe(true);
    expect(await window.boxes("selection")).toEqual(selection);
    expect(await value(trackPanel, "Fingering")).toBe("String 1, fret 2");

    await selectTrack(1);
    await window.click((await window.frets())[0]);
    expect(await value(trackPanel, "Sounding")).toBe("E4");
    expect(await value(trackPanel, "Fingering")).toBe("String 1, fret 0");
    await selectTrack(2);
    await window.click((await window.frets())[0]);
    expect(await window.text()).toBe(caret);
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(submits).toBe(1);

    const moved = await window.change("Alt+ArrowDown");
    expect(firstTone(moved.page, 2)).toMatchObject({ note: edited.note, midi: 66, stop: { string: 2, fret: 7 } });
    expect(await value(trackPanel, "Fingering")).toBe("String 2, fret 7");
    expect(await marker.locator("..").textContent()).toBe("Selected fret 7");
    const restored = await window.change(shortcuts.undo);
    expect(firstTone(restored.page, 2)).toEqual(edited);
    const original = await window.change(shortcuts.undo);
    expect(firstTone(original.page, 2)).toMatchObject({ note: edited.note, midi: 64, stop: { string: 1, fret: 0 } });
    expect(await window.boxes("selection")).toHaveLength(2);
    expect(await window.hasFocus()).toBe(true);

    await window.goTo(2);
    expect(await value(trackPanel, "At caret")).toBe("Empty");
    expect(await trackPanel.getByText("Sounding", { exact: true }).count()).toBe(0);
    expect(await marker.count()).toBe(0);
    expect(submits).toBe(4);
    expect(window.complaints).toEqual([]);
  } finally {
    await page.close();
  }
});
