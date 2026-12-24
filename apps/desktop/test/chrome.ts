import { fileURLToPath } from "node:url";
import type { Box } from "@too-loud/notation-adapter";
import { type Browser, type ConsoleMessage, chromium, type Page, type Request } from "playwright-core";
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
  open(options?: Parameters<typeof openWindow>[2]): Promise<Window> {
    return openWindow(this.browser, `${this.server.resolvedUrls?.local[0]}`, options);
  }

  async end(): Promise<void> {
    await this.browser.close();
    await this.server.close();
  }
}

/** A window has this time to get ready, together with its second page if it needs one. */
const OPENING = 30_000;
/** A page that is given up has this time to close. */
const CLOSING = 5000;

/**
 * Chrome drops every request that still waits for a connection, even to this
 * computer, when a network interface comes or goes, such as that of a
 * container. No page can help that.
 */
class Dropped extends Error {}
const isDropped = (reason: string) => reason.includes("net::ERR_NETWORK_CHANGED");

/** What Chrome lets a page throw when something did not load. The failed request tells why. */
const isAboutLoading = (error: Error) => /^(NetworkError|TypeError: Failed to fetch)/.test(String(error));

const isComplaint = (message: ConsoleMessage) => ["error", "warning"].includes(message.type());

/**
 * Opens the window in a new page and waits until it is ready.
 *
 * If Chrome has dropped a file of that page, and nothing else went wrong, the
 * page is closed and a second one gets the rest of the time. There is no third.
 */
export async function openWindow(
  browser: Pick<Browser, "newPage">,
  address: string,
  { scale = 1, width = 1360, height = 820, path = "" } = {},
): Promise<Window> {
  /** What went wrong on each page. */
  const pages: Error[][] = [];
  const late = timeLimit(OPENING, `the window was not ready after ${OPENING / 1000} seconds`);
  const open = () => {
    const troubles: Error[] = [];
    pages.push(troubles);
    const coming = browser.newPage({ viewport: { width, height }, deviceScaleFactor: scale });
    // A slow renderer shows no caret before its first layout.
    return openPage({ coming, url: address + path, hasCaret: !path, troubles, late: late.passed });
  };
  try {
    return await open().catch((error) => {
      if (error instanceof Dropped) return open();
      throw error;
    });
  } catch (error) {
    // The end of a wait alone does not say why, so everything else that went wrong is told after it.
    const [first = [], second] = pages;
    const text = textOf([error as Error, ...(second ?? first)]);
    const failure = new Error(second ? `${text}\nOn the first page:\n${textOf(first)}` : text, { cause: error });
    // Vitest prints failures with the same stack only once. So this one has its place in the check, all
    // that went wrong, and the stack of the error that ended the start.
    failure.stack += `\n${asWords(`${(error as Error).stack}`)}`;
    throw failure;
  } finally {
    late.stop();
  }
}

/** The messages of these errors, each of them once and without the log that Playwright adds. */
function textOf(errors: readonly Error[]): string {
  return [...new Set(errors.map(({ message }) => asWords(message.replace(/\nCall log:.*/s, ""))))].join("\n");
}

/** Vitest takes a line that begins with "at" for a place in a file, and can fail on those of a page. */
const asWords = (text: string) => text.replace(/^( *)at /gm, "$1in ");

interface Opening {
  readonly coming: Promise<Page>;
  readonly url: string;
  readonly hasCaret: boolean;
  /** Everything that has gone wrong on this page so far. */
  readonly troubles: Error[];
  /** Fails when the time is over. */
  readonly late: Promise<never>;
}

/** Tries it with one page. It fails with `Dropped` only if nothing else went wrong. */
async function openPage({ coming, url, hasCaret, troubles, late }: Opening): Promise<Window> {
  const page = await Promise.race([coming, late]).catch((error) => {
    // The page can still come, but nobody needs it any more.
    coming.then((page) => page.close()).catch(() => {});
    throw error;
  });

  // The first file that does not load, or the first exception, ends the wait.
  let stop: (error: Error) => void = () => {};
  const failed = new Promise<never>((_, reject) => {
    stop = reject;
  });
  const fail = (error: Error) => {
    troubles.push(error);
    stop(error);
  };
  const lose = (reason: string, message: string) => {
    // A closing page gives up its requests. That is no trouble.
    if (!reason.includes("net::ERR_ABORTED")) fail(isDropped(reason) ? new Dropped(message) : new Error(message));
  };
  const onRequestFailed = (request: Request) => {
    const reason = request.failure()?.errorText ?? "";
    lose(reason, `${request.url()}: ${reason}`);
  };
  const onPageError = (error: Error) => {
    if (!isAboutLoading(error)) fail(error);
  };
  const onConsole = (message: ConsoleMessage) => {
    if (isComplaint(message) && !isDropped(message.text())) troubles.push(new Error(message.text()));
  };
  page.on("requestfailed", onRequestFailed);
  page.on("pageerror", onPageError);
  page.on("console", onConsole);

  const load = async () => {
    const window = new Window(page, await shortcutsIn(page));
    await page.goto(url, { timeout: 0, waitUntil: "commit" }).catch((error: Error) => {
      if (error.message.includes("net::")) lose(error.message, error.message);
      throw error;
    });
    await page.waitForSelector("#caret-text", { state: "attached", timeout: 0 });
    if (hasCaret) await page.waitForSelector(".caret");
    await window.settle();
    return window;
  };
  const loading = load();
  const giveUp = async () => {
    await page.close();
    // Now everything that still waits for the page ends too.
    await loading.catch(() => {});
    page.removeAllListeners();
  };

  try {
    return await Promise.race([loading, failed, late]);
  } catch (error) {
    const mayRepeat = error instanceof Dropped;
    const patience = timeLimit(CLOSING, "the page does not close");
    const end = Promise.race([giveUp(), patience.passed, ...(mayRepeat ? [late] : [])]);
    await end.catch((reason: Error) => troubles.push(reason));
    patience.stop();
    // Another fault can show up until the page is closed. Then a second page would hide it.
    throw (mayRepeat && troubles.find((trouble) => !(trouble instanceof Dropped))) || error;
  } finally {
    page.off("requestfailed", onRequestFailed);
    page.off("pageerror", onPageError);
    page.off("console", onConsole);
  }
}

/** Fails after some time, unless it is stopped. */
function timeLimit(time: number, message: string) {
  let stop = () => {};
  const passed = new Promise<never>((_, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), time);
    stop = () => clearTimeout(timer);
  });
  return { passed, stop };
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
      if (isComplaint(message)) this.complaints.push(message.text());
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
