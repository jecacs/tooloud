import type { Page } from "playwright-core";

/** Playwright chords for the editor shortcuts used by the browser checks. */
export function editorShortcuts(platform: string) {
  const mac = /Mac|iPhone|iPad/.test(platform);
  const command = mac ? "Meta" : "Control";
  return {
    undo: `${command}+z`,
    redo: mac ? "Shift+Meta+z" : "Control+y",
    firstBar: `${command}+Home`,
    lastBar: `${command}+End`,
    nextBar: `${command}+ArrowRight`,
    staff: `${command}+ArrowUp`,
    tab: `${command}+ArrowDown`,
    zoomIn: `${command}+=`,
    zoomOut: `${command}+-`,
    resetZoom: `${command}+0`,
  };
}

export async function shortcutsIn(page: Page): Promise<ReturnType<typeof editorShortcuts>> {
  return editorShortcuts(await page.evaluate(() => navigator.platform));
}
