import { fileURLToPath } from "node:url";
import type { Box } from "@too-loud/notation-adapter";
import { type Browser, chromium, type Page, type Request } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import type { Submitted } from "../src/session/protocol.ts";
import { type editorShortcuts, shortcutsIn } from "./shortcuts.ts";

const root = fileURLToPath(new URL("..", import.meta.url));

export interface Point {
  readonly x: number;
  readonly y: number;
}

export interface Ink extends Point {
  readonly text: string;
  readonly width: number;
}

/**
 * Chrome drops all that it is loading, even from this computer, when a network
 * interface comes or goes, such as that of a container. No page can help that.
 */
const isDropped = (reason = "") => reason.includes("net::ERR_NETWORK_CHANGED");

/** Serves the window with the real Rust session and opens it in Google Chrome. */
export class Desk {
  private readonly server: ViteDevServer;
  private readonly browser: Browser;

  static async start(): Promise<Desk> {
    const server = await createServer({ root, server: { port: 5300, strictPort: false }, logLevel: "error" });
    await server.listen();
    return new Desk(server, await chromium.launch({ channel: "chrome" }));
  }

  private constructor(server: ViteDevServer, browser: Browser) {
    this.server = server;
    this.browser = browser;
  }

  /** Opens the window as a musician finds it. Nothing is clicked. */
  async open({ scale = 1, width = 1360, height = 820, path = "" } = {}): Promise<Window> {
    const page = await this.browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale });
    const window = new Window(page, await shortcutsIn(page));
    const loadAgain = (request: Request) => {
      if (isDropped(request.failure()?.errorText)) void page.reload().catch(() => {});
    };
    page.on("requestfailed", loadAgain);
    // A busy computer loads the page slowly, and a slow renderer shows no caret before its first layout.
    await page.goto(`${this.server.resolvedUrls?.local[0]}${path}`, { timeout: 30_000, waitUntil: "commit" });
    await page.waitForSelector("#caret-text", { state: "attached", timeout: 30_000 });
    page.off("requestfailed", loadAgain);
    if (!path) await page.waitForSelector(".caret");
    await window.settle();
    return window;
  }

  async end(): Promise<void> {
    await this.browser.close();
    await this.server.close();
  }
}

export class Window {
  readonly page: Page;
  readonly shortcuts: ReturnType<typeof editorShortcuts>;
  /** Everything that the page complained about. */
  readonly complaints: string[] = [];
  /** Calls to Rust that have no answer yet. */
  private waiting = 0;

  constructor(page: Page, shortcuts: ReturnType<typeof editorShortcuts>) {
    this.page = page;
    this.shortcuts = shortcuts;
    // A missing element should fail the test soon.
    page.setDefaultTimeout(5000);
    page.on("request", () => (this.waiting += 1));
    page.on("requestfinished", () => (this.waiting -= 1));
    page.on("requestfailed", () => (this.waiting -= 1));
    page.on("pageerror", (error) => this.complaints.push(String(error)));
    page.on("console", (message) => {
      if (["error", "warning"].includes(message.type()) && !isDropped(message.text())) {
        this.complaints.push(message.text());
      }
    });
  }

  async press(...keys: string[]): Promise<void> {
    for (const key of keys) await this.page.keyboard.press(key);
    await this.settle();
  }

  /** Presses keys that make one change, and returns the answer of Rust to it. */
  async change(...keys: string[]): Promise<Submitted> {
    const [answer] = await Promise.all([
      this.page.waitForResponse(
        (response) =>
          new URL(response.url()).pathname === "/session" && response.request().postDataJSON()?.call === "submit",
      ),
      this.press(...keys),
    ]);
    const { ok } = (await answer.json()) as { ok?: Submitted };
    if (!ok) throw new Error("the session took the change for a mistake");
    return ok;
  }

  /** Clicks on something in the visible part of the sheet. */
  async click(at: Point | undefined): Promise<void> {
    const inSight =
      at && (await this.page.evaluate(({ x, y }) => document.elementFromPoint(x, y)?.closest(".sheet"), at));
    if (!at || !inSight) throw new Error("there is nothing to click");
    await this.page.mouse.click(at.x, at.y);
    await this.settle();
  }

  async choose(score: string): Promise<void> {
    await this.page.selectOption("select", score);
    await this.settle();
  }

  /** Goes to a bar by its number in the field below the score. */
  async goTo(bar: number | string): Promise<void> {
    const field = this.page.getByLabel("Bar", { exact: true });
    await field.fill(String(bar));
    await field.press("Enter");
    await this.settle();
  }

  /** Waits until every answer has arrived and its drawing is on the screen. */
  async settle(): Promise<void> {
    let quiet = 0;
    while (quiet < 2) {
      await this.page.evaluate(() => new Promise((resolve) => requestAnimationFrame(resolve)));
      quiet = this.waiting === 0 ? quiet + 1 : 0;
    }
  }

  /** What a screen reader hears, such as "Bar 1, beat 1, string 1: empty". */
  text(): Promise<string> {
    return this.page.locator("#caret-text").innerText();
  }

  /** The zoom as the window shows it, such as "100 %". */
  size(): Promise<string> {
    return this.page.getByLabel("Size of the score").innerText();
  }

  /** How wide the drawing is, in points of the page. */
  drawingWidth(): Promise<number> {
    return this.page.locator(".drawing > div").evaluate((drawing) => drawing.getBoundingClientRect().width);
  }

  message(): Promise<string> {
    return this.page.locator(".message").innerText();
  }

  hasFocus(): Promise<boolean> {
    return this.page.evaluate(() => document.activeElement?.className === "sheet");
  }

  /** The centers of the noteheads, read from the ink and not from our geometry. */
  heads(): Promise<Ink[]> {
    return this.ink("[\uE0A2-\uE0A4\uE0A9]");
  }

  /** The centers of the fret numbers. */
  frets(): Promise<Ink[]> {
    return this.ink("[0-9]+", "middle");
  }

  /** The notehead of the note with this fret, which must be on the page only once. */
  async headOf(fret: string): Promise<Ink | undefined> {
    const number = (await this.frets()).find(({ text }) => text === fret);
    const above = (await this.heads()).filter(({ x, y }) => number && Math.abs(x - number.x) < 3 && y < number.y);
    return above.at(-1);
  }

  /** The clefs that say TAB. */
  tabClefs(): Promise<Ink[]> {
    return this.ink("\uE06D");
  }

  /** The bass clefs, for the left hand of a piano. */
  bassClefs(): Promise<Ink[]> {
    return this.ink("\uE062");
  }

  /** Where alphaTab's credit stands. Its letters are the only curves in the outline of the staff lines. */
  credit(): Promise<Box | null> {
    return this.page.evaluate(() => {
      for (const outline of document.querySelectorAll('.drawing path[fill="#A5A5A5"]')) {
        const letters = outline.getAttribute("d")?.match(/M[^MC]*C[^M]*/g);
        if (!letters) continue;
        const alone = outline.cloneNode() as Element;
        alone.setAttribute("d", letters.join(""));
        outline.after(alone);
        const { x, y, width, height } = alone.getBoundingClientRect();
        alone.remove();
        return { x, y, width, height };
      }
      return null;
    });
  }

  /** Finds drawn texts from left to right and from top to bottom. */
  private async ink(pattern: string, baseline = ""): Promise<Ink[]> {
    return this.page.evaluate(
      ([pattern, baseline]) => {
        const texts = [...document.querySelectorAll<SVGTextElement>(".drawing text")].filter(
          (text) =>
            new RegExp(`^${pattern}$`).test(text.textContent ?? "") &&
            (baseline === "" || text.style.dominantBaseline === baseline),
        );
        return texts
          .map((text) => {
            // A notehead is centered on its baseline, and so is a fret number.
            const onScreen = ({ x, y }: DOMPoint) =>
              new DOMPoint(x, y).matrixTransform(text.getScreenCTM() ?? undefined);
            const start = onScreen(text.getStartPositionOfChar(0));
            const end = onScreen(text.getEndPositionOfChar(text.getNumberOfChars() - 1));
            return {
              x: (start.x + end.x) / 2,
              y: start.y,
              width: end.x - start.x,
              text: text.textContent ?? "",
            };
          })
          .sort((a, b) => (Math.abs(a.x - b.x) > 3 ? a.x - b.x : a.y - b.y));
      },
      [pattern, baseline] as const,
    );
  }

  /** The boxes with a class, such as "caret" or "selection". */
  boxes(name: string): Promise<Box[]> {
    return this.page.evaluate((name) => {
      return [...document.querySelectorAll(`.${name}`)].map((element) => {
        const { x, y, width, height } = element.getBoundingClientRect();
        return { x, y, width, height };
      });
    }, name);
  }

  /** The centers of these boxes. */
  async marks(name: string): Promise<Point[]> {
    return (await this.boxes(name)).map(({ x, y, width, height }) => ({ x: x + width / 2, y: y + height / 2 }));
  }

  /** Tells whether all of something shows, such as "caret". The scroll bars of the sheet hide what is below them. */
  isInSight(name: string): Promise<boolean> {
    return this.page.evaluate((name) => {
      const box = document.querySelector(`.${name}`)?.getBoundingClientRect();
      const sheet = document.querySelector(".sheet");
      if (!box || !sheet) return false;
      const { left, top } = sheet.getBoundingClientRect();
      const [right, bottom] = [left + sheet.clientWidth, top + sheet.clientHeight];
      // The browser scrolls by whole points, so an edge can miss by less than one.
      return left - box.left < 1 && box.right - right < 1 && top - box.top < 1 && box.bottom - bottom < 1;
    }, name);
  }

  caretInSight(): Promise<boolean> {
    return this.isInSight("caret");
  }
}
