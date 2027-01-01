import { fileURLToPath } from "node:url";
import type { Box } from "@too-loud/notation-adapter";
import { type Browser, type ConsoleMessage, chromium, type Page, type Request, type Route } from "playwright-core";
import { createServer, type ViteDevServer } from "vite";
import type { Page as ScorePage, Submitted } from "../src/session/protocol.ts";
import { consumeExpectedAbort, isBrowserComplaint, registerPageComplaints } from "./chrome-complaints.ts";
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

export const panes = {
  "Editing palette": ".editing-palette",
  Inspector: ".inspector",
  "Global view": ".global-view",
} as const;

export type Pane = keyof typeof panes;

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
const NETWORK_CHANGED = "net::ERR_NETWORK_CHANGED";
const REQUEST_ABORTED = "net::ERR_ABORTED";

/** What Chrome lets a page throw when something did not load. The failed request tells why. */
const isAboutLoading = ({ name, message }: Error) =>
  (name === "NetworkError" && message === "A network error occurred.") ||
  (name === "TypeError" &&
    (message === "Failed to fetch" || /^Failed to fetch dynamically imported module: https?:\/\/\S+$/.test(message)));

const isDroppedResource = (message: ConsoleMessage) =>
  message.type() === "error" &&
  message.text() === `Failed to load resource: ${NETWORK_CHANGED}` &&
  !message.args?.().length;

/** Match the navigation result, before Playwright's URL or call log. */
const navigationCode = (message: string) => /^page\.goto: (net::ERR_[A-Z_]+)(?= at |;|\r?\n|$)/.exec(message)?.[1];

function isMainNavigation(request: Request, page: Page): boolean {
  try {
    if (!request.isNavigationRequest()) return false;
    const frame = request.frame();
    return !!frame && frame === page.mainFrame();
  } catch {
    // Playwright may report a navigation before its frame is available.
    return false;
  }
}

/** These rejections are expected from operations interrupted by our own close. */
const isClosedTarget = ({ message }: Error) =>
  /^(?:page\.(?:evaluate|goto|waitForSelector): )?Target page, context or browser has been closed(?:\r?\n|$)/.test(
    message,
  );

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
  const retiring = new AbortController();
  const { signal } = retiring;
  const remember = (error: Error) => {
    if (!troubles.includes(error)) troubles.push(error);
  };
  const fail = (error: Error) => {
    remember(error);
    // A browser call may finish in the same turn as a startup event fails.
    retiring.abort();
    stop(error);
  };
  let closing = false;
  let documentAbort: Error | undefined;
  const onRequestFailed = (request: Request) => {
    const reason = request.failure()?.errorText ?? "";
    if (reason === REQUEST_ABORTED) {
      if (!closing && isMainNavigation(request, page)) {
        documentAbort ??= new Error(`${request.url()}: ${reason}`);
        fail(documentAbort);
      }
      return;
    }
    const message = `${request.url()}: ${reason}`;
    fail(reason === NETWORK_CHANGED ? new Dropped(message) : new Error(message));
  };
  const onPageError = (error: Error) => {
    if (!isAboutLoading(error)) fail(error);
  };
  const onConsole = (message: ConsoleMessage) => {
    if (isBrowserComplaint(message) && !isDroppedResource(message)) remember(new Error(message.text()));
  };
  const onCrash = () => fail(new Error("Page crashed"));
  const onClose = () => {
    if (!closing) fail(new Error("Page closed during startup"));
  };
  page.on("requestfailed", onRequestFailed);
  page.on("pageerror", onPageError);
  page.on("console", onConsole);
  page.on("crash", onCrash);
  page.on("close", onClose);

  let window: Window | undefined;
  const load = async () => {
    const shortcuts = await shortcutsIn(page);
    signal.throwIfAborted();
    window = new Window(page, shortcuts, hasCaret);
    signal.throwIfAborted();
    await page.goto(url, { timeout: 0, waitUntil: "commit" }).catch((error: Error) => {
      const code = navigationCode(error.message);
      if (code === NETWORK_CHANGED) throw new Dropped(error.message, { cause: error });
      if (code === REQUEST_ABORTED) {
        // The request may have reported this abort before we started closing.
        if (documentAbort) throw documentAbort;
        if (closing) throw signal.reason;
        documentAbort = error;
      }
      if (closing && /^page\.goto: Navigation failed because page was closed!(?:\r?\n|$)/.test(error.message)) {
        throw signal.reason;
      }
      throw error;
    });
    signal.throwIfAborted();
    await page.waitForSelector("#caret-text", { state: "attached", timeout: 0 });
    signal.throwIfAborted();
    if (hasCaret) await page.waitForSelector(".caret");
    await window.settle(signal);
    signal.throwIfAborted();
    return window;
  };
  const loading = load().catch((error: Error) => {
    // An event can win the race before the browser call reports its own failure.
    if (error !== signal.reason && !(closing && isClosedTarget(error))) remember(error);
    throw error;
  });
  try {
    const ready = await Promise.race([loading, failed, late]);
    // An event can still fail startup before the window is handed over.
    if (signal.aborted) await failed;
    ready.checkComplaintsAtTestEnd();
    return ready;
  } catch (error) {
    retiring.abort();
    const patience = timeLimit(CLOSING, "the page does not close");
    const closeAndDrain = async () => {
      closing = true;
      await page.close();
      // Loading records its own rejection. Wait for it before deciding on a retry.
      await loading.catch(() => {});
    };
    try {
      await Promise.race([closeAndDrain(), patience.passed, late]);
    } catch (reason) {
      remember(reason as Error);
    } finally {
      patience.stop();
      window?.unlisten();
    }
    // A different fault can show up until retirement ends. A second page would hide it.
    throw (error instanceof Dropped && troubles.find((trouble) => !(trouble instanceof Dropped))) || error;
  } finally {
    page.off("requestfailed", onRequestFailed);
    page.off("pageerror", onPageError);
    page.off("console", onConsole);
    page.off("crash", onCrash);
    page.off("close", onClose);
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
  /** Detaches the window's listeners if startup fails. */
  readonly unlisten: () => void;
  /** Calls to Rust that have no answer yet. */
  private waiting = 0;
  private readonly complaintSources: string[] = [];
  private readonly expectedAborts = new Map<string, number>();
  private readonly hasCaret: boolean;

  constructor(page: Page, shortcuts: ReturnType<typeof editorShortcuts>, hasCaret = true) {
    this.page = page;
    this.shortcuts = shortcuts;
    this.hasCaret = hasCaret;
    // A missing element should fail the test soon.
    page.setDefaultTimeout(5000);
    const onRequest = () => (this.waiting += 1);
    const onRequestEnd = () => (this.waiting -= 1);
    const onPageError = (error: Error) => {
      this.complaints.push(String(error));
      this.complaintSources.push(error.stack ?? this.page.url?.() ?? "");
    };
    const onConsole = (message: ConsoleMessage) => {
      if (isBrowserComplaint(message) && !consumeExpectedAbort(message, this.expectedAborts)) {
        this.complaints.push(message.text());
        const source = message.location?.();
        this.complaintSources.push(
          source?.url ? `${source.url}:${source.lineNumber}:${source.columnNumber}` : (this.page.url?.() ?? ""),
        );
      }
    };
    page.on("request", onRequest);
    page.on("requestfinished", onRequestEnd);
    page.on("requestfailed", onRequestEnd);
    page.on("pageerror", onPageError);
    page.on("console", onConsole);
    this.unlisten = () => {
      page.off("request", onRequest);
      page.off("requestfinished", onRequestEnd);
      page.off("requestfailed", onRequestEnd);
      page.off("pageerror", onPageError);
      page.off("console", onConsole);
    };
  }

  checkComplaintsAtTestEnd(): void {
    registerPageComplaints(this.page, this.complaints, this.expectedAborts, this.complaintSources);
  }

  async abortExpectedRequest(route: Route): Promise<void> {
    const url = route.request().url();
    this.expectedAborts.set(url, (this.expectedAborts.get(url) ?? 0) + 1);
    await route.abort("failed");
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
    const picker = this.page.getByRole("combobox", { name: "Open a score", exact: true });
    if (!this.hasCaret) {
      // Controlled renderers leave the next drawing to the test.
      await picker.selectOption(score);
      await this.settle();
      return;
    }
    const [answer] = await Promise.all([
      this.page.waitForResponse((response) => {
        if (new URL(response.url()).pathname !== "/session") return false;
        const request = response.request().postDataJSON();
        return request?.call === "open" && request.score === score;
      }),
      picker.selectOption(score),
    ]);
    await this.settle();
    const reply = (await answer.json()) as { ok: ScorePage } | { error: { message: string } };
    if ("error" in reply) throw new Error(reply.error.message);
    await this.page.waitForFunction((session) => {
      const active = document.querySelector(
        '[role="tablist"][aria-label="Open scores"] [data-document][aria-selected="true"]',
      );
      const drawing = document.querySelector("main .sheet .editable-score:not([inert]) .drawing > div");
      // The selected document owns the mounted sheet. Its editing ink may arrive after the reply.
      if (active?.getAttribute("data-document") !== session || !drawing) return false;
      const { width, height } = drawing.getBoundingClientRect();
      return width > 0 && height > 0 && getComputedStyle(drawing).visibility === "visible";
    }, reply.ok.score.session);
  }

  /** Goes to a bar by its number in the field below the score. */
  async goTo(bar: number | string): Promise<void> {
    const field = this.page.getByLabel("Bar", { exact: true });
    await field.fill(String(bar));
    await field.press("Enter");
    await this.settle();
  }

  /** Waits until every answer has arrived and its drawing is on the screen. */
  async settle(signal?: AbortSignal): Promise<void> {
    let quiet = 0;
    while (quiet < 2) {
      signal?.throwIfAborted();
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

  /** The width offered to the renderer, excluding sheet padding and the scrollbar. */
  drawingRoom(): Promise<number> {
    return this.page.locator(".drawing").evaluate((drawing) => drawing.clientWidth);
  }

  /** The visible client rectangle in the same viewport coordinates as the ink. */
  sheetClient(): Promise<Box> {
    return this.page.locator(".sheet").evaluate((sheet) => {
      const { x, y } = sheet.getBoundingClientRect();
      return { x: x + sheet.clientLeft, y: y + sheet.clientTop, width: sheet.clientWidth, height: sheet.clientHeight };
    });
  }

  paneToggle(name: Pane) {
    return this.page.getByRole("button", { name, exact: true });
  }

  async togglePane(name: Pane): Promise<void> {
    await this.paneToggle(name).click();
    await this.settle();
  }

  /** Finds uncovered background in the named region. Child controls and score ink are excluded. */
  blankPoints(region: string): Promise<Point[]> {
    return this.page.locator(region).evaluate((area) => {
      const { left, top } = area.getBoundingClientRect();
      const points: Point[] = [];
      for (let dy = 2; dy < area.clientHeight; dy += 7) {
        for (let dx = 2; dx < area.clientWidth; dx += 11) {
          const x = Math.floor(left + area.clientLeft + dx);
          const y = Math.floor(top + area.clientTop + dy);
          const target = document.elementFromPoint(x, y);
          if (target === area || (area.matches(".sheet") && target?.matches(".page") && area.contains(target))) {
            points.push({ x, y });
          }
        }
      }
      return points;
    });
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
      const { x, y } = sheet.getBoundingClientRect();
      const left = x + sheet.clientLeft;
      const top = y + sheet.clientTop;
      const [right, bottom] = [left + sheet.clientWidth, top + sheet.clientHeight];
      // The browser scrolls by whole points, so an edge can miss by less than one.
      return left - box.left < 1 && box.right - right < 1 && top - box.top < 1 && box.bottom - bottom < 1;
    }, name);
  }

  caretInSight(): Promise<boolean> {
    return this.isInSight("caret");
  }
}
