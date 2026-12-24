/** How the checks in Chrome open their window, with pages that fail when a test says so. It needs no Chrome. */
import { EventEmitter } from "node:events";
import type { Page } from "playwright-core";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";
import { openWindow, type Window } from "./chrome.ts";

const ADDRESS = "http://localhost:5300/";
const DROPPED = "net::ERR_NETWORK_CHANGED";
const REFUSED = "net::ERR_CONNECTION_REFUSED";
const GIVEN_UP = "net::ERR_ABORTED";

/** What is asked of a page, in this order. A plan says how a step goes, and without one it goes well. */
const STEPS = ["page", "platform", "goto", "#caret-text", ".caret", "frame", "close"] as const;
type Step = (typeof STEPS)[number];
type RequestSource = "subresource" | "document" | "subframe" | "unknown frame";
type Plan = Partial<Record<Step, (page: FakePage) => unknown>> & {
  /** What is said about a document that still loads when the page closes. */
  readonly end?: string;
  readonly onCaretTimeout?: (page: FakePage) => void;
};

const turn = () => new Promise((resolve) => setImmediate(resolve));
const forever = () => new Promise(() => {});

/** Lets everything happen that waits neither for the time nor for the test. */
async function idle() {
  for (let turns = 0; turns < 40; turns += 1) await turn();
}

async function pass(time: number) {
  await idle();
  await vi.advanceTimersByTimeAsync(time);
  await idle();
}

/** A step that ends when the test says so. */
function held() {
  let release = () => {};
  const step = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { step: () => step, release };
}

/** Answers like a page of Playwright: when it closes, every question that is still open ends with an error. */
class FakePage extends EventEmitter {
  isClosed = false;
  refusedClose = false;
  openQuestions = 0;
  private hasAddress = false;
  private timeout = 30_000;
  private readonly closing = held();
  private readonly topFrame = {};
  private readonly chrome: FakeChrome;
  private readonly plan: Plan;

  constructor(chrome: FakeChrome, plan: Plan) {
    super();
    this.chrome = chrome;
    this.plan = plan;
  }

  setDefaultTimeout(timeout: number) {
    this.timeout = timeout;
  }

  /** Before a page has an address it is only asked for the platform, and after that only for frames. */
  async evaluate() {
    await this.answer(this.hasAddress ? "frame" : "platform", "evaluate", 0);
    return "Linux x86_64";
  }

  async goto(address: string, { timeout = this.timeout } = {}) {
    this.hasAddress = true;
    this.chrome.addresses.push(address);
    this.chrome.startLoading();
    await this.answer("goto", "goto", timeout).finally(() => this.chrome.endLoading());
  }

  async reload() {
    this.chrome.write(this, "reload");
    this.chrome.startLoading();
    await turn();
    this.chrome.endLoading();
  }

  async waitForSelector(selector: "#caret-text" | ".caret", { timeout = this.timeout, state = "visible" } = {}) {
    if (selector === "#caret-text" && state !== "attached") throw new Error("only a screen reader finds this text");
    await this.answer(selector, "waitForSelector", timeout);
  }

  async close() {
    this.chrome.write(this, "close");
    if (this.isClosed) return;
    await turn();
    try {
      await this.plan.close?.(this);
    } catch (error) {
      this.refusedClose = true;
      throw error;
    }
    this.didClose();
  }

  didClose() {
    if (this.isClosed) return;
    this.isClosed = true;
    this.emit("close");
    this.closing.release();
  }

  mainFrame() {
    return this.topFrame;
  }

  asks(file: string, reason = "", source: RequestSource = "subresource") {
    const request = {
      url: () => ADDRESS + file,
      failure: () => ({ errorText: reason }),
      isNavigationRequest: () => source !== "subresource",
      frame: () => {
        if (source === "unknown frame") throw new Error("The request does not have a frame");
        return source === "subframe" ? {} : this.mainFrame();
      },
    };
    this.emit("request", request);
    return request;
  }

  /** Chrome tells the reason twice, for the request and in the console. */
  loses(file: string, reason = DROPPED, source: RequestSource = "subresource") {
    this.emit("requestfailed", this.asks(file, reason, source));
    if (reason !== GIVEN_UP) this.says(`Failed to load resource: ${reason}`);
  }

  says(text: string, type = "error", args: readonly unknown[] = []) {
    this.emit("console", { type: () => type, text: () => text, args: () => args });
  }

  throws(name: string, message: string) {
    this.emit("pageerror", Object.assign(new Error(message), { name }));
  }

  private async answer(step: Step, call: string, timeout: number) {
    const lost = (call === "goto" && this.plan.end) || "Target page, context or browser has been closed";
    if (this.isClosed) throw new Error(`page.${call}: ${lost}`);
    this.chrome.write(this, step);
    this.openQuestions += 1;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const late = new Promise<string>((resolve) => {
      if (timeout > 0) {
        timer = setTimeout(() => {
          if (step === ".caret") this.plan.onCaretTimeout?.(this);
          resolve(`Timeout ${timeout}ms exceeded.`);
        }, timeout);
      }
    });
    const work = async () => {
      await turn();
      await this.plan[step]?.(this);
    };
    try {
      const closed = this.closing.step().then(turn);
      const failure = await Promise.race([work(), late, closed.then(() => lost)]);
      if (failure) throw new Error(`page.${call}: ${failure}`);
    } finally {
      clearTimeout(timer);
      this.openQuestions -= 1;
    }
  }
}

class FakeChrome {
  readonly pages: FakePage[] = [];
  readonly options: unknown[] = [];
  readonly addresses: string[] = [];
  /** Everything that was asked, with the number of the page, such as "1 goto". */
  readonly journal: string[] = [];
  /** How many pages load right now, and how many did at most. */
  loading = 0;
  mostLoading = 0;
  /** Questions to earlier pages that were still open when a new page or a result came. */
  leftOpen = 0;
  private readonly plans: readonly Plan[];

  constructor(plans: readonly Plan[]) {
    this.plans = plans;
  }

  async newPage(options?: object): Promise<Page> {
    const page = new FakePage(this, this.plans[this.options.length] ?? {});
    this.options.push(options);
    this.journal.push(`${this.options.length} page`);
    this.countOpen();
    await turn();
    await this.plans[this.options.length - 1]?.page?.(page);
    this.pages.push(page);
    return page as unknown as Page;
  }

  write(page: FakePage, what: string) {
    this.journal.push(`${this.pages.indexOf(page) + 1} ${what}`);
  }

  countOpen() {
    for (const { openQuestions } of this.pages) this.leftOpen += openQuestions;
  }

  startLoading() {
    this.loading += 1;
    this.mostLoading = Math.max(this.mostLoading, this.loading);
  }

  endLoading() {
    this.loading -= 1;
  }
}

let chrome: FakeChrome;
let window: Window | undefined;
let error: Error | undefined;

/** Opens a window with a plan for each page. The promise ends when the window is there or has failed. */
async function open(plans: Plan[] = [], options?: Parameters<typeof openWindow>[2]) {
  chrome = new FakeChrome(plans);
  window = undefined;
  error = undefined;
  try {
    window = await openWindow(chrome, ADDRESS, options);
  } catch (reason) {
    error = reason as Error;
  }
  if (window) chrome.countOpen();
}

function page(number: number): FakePage {
  const page = chrome.pages[number - 1];
  if (!page) throw new Error(`there is no page ${number}`);
  return page;
}

/** The steps of a page up to one of them, such as "1 page", "1 platform" and "1 goto". */
const upTo = (number: number, step: Step) => STEPS.slice(0, STEPS.indexOf(step) + 1).map((step) => `${number} ${step}`);
/** All steps of a page that opens well. It has to be quiet for two frames. */
const whole = (number: number) => [...upTo(number, "frame"), `${number} frame`];

const navigationFailure = (reason: string) =>
  new Error(`page.goto: ${reason} at ${ADDRESS}\nCall log:\n  - navigating to "${ADDRESS}"\n`);
const lostDocument = (reason: string) => (page: FakePage) => {
  page.loses("", reason, "document");
  throw navigationFailure(reason);
};
/** Something happens to the page, and the step never ends. */
const stuckAfter =
  (...happens: ((page: FakePage) => void)[]) =>
  (page: FakePage) => {
    for (const happen of happens) happen(page);
    return forever();
  };
const dropped = (page: FakePage) => page.loses("App.tsx");
const abortedDocument = (page: FakePage) => page.loses("", GIVEN_UP, "document");
const refused = (page: FakePage) => page.loses("main.tsx", REFUSED);
const threw = (page: FakePage) => page.throws("Error", "the other fault");
const said = (page: FakePage) => page.says("the other fault");
/** React writes like this. */
const LATER = ["a later fault", "", "in several lines"];
const saidLater = (page: FakePage) => page.says(LATER.join("\n"));

/** The fault that ended the start, and then everything else that went wrong. */
const told = () => error?.message.split("\n") ?? [];
const ON_THE_FIRST_PAGE = "On the first page:";
const callerListener = () => {};

function expectOnlyCallerListener(page: FakePage) {
  expect(page.eventNames()).toEqual(["requestfailed"]);
  expect(page.listeners("requestfailed")).toEqual([callerListener]);
}

/** Two pages never load at once, and nothing is left but the window that was handed over. */
function expectNothingLeft() {
  expect(chrome.mostLoading).toBeLessThanOrEqual(1);
  expect(chrome.loading).toBe(0);
  expect(vi.getTimerCount()).toBe(0);
  for (const page of chrome.pages) {
    const isOpen = window?.page === (page as unknown as Page);
    expect(page.isClosed).toBe(!isOpen && !page.refusedClose);
    expect(page.openQuestions).toBe(0);
    // An open window listens to its page once for each event.
    const listeners = page
      .eventNames()
      .map((event) => page.listeners(event).filter((listener) => listener !== callerListener).length)
      .filter((count) => count > 0);
    expect(listeners).toEqual(isOpen ? [1, 1, 1, 1, 1] : []);
  }
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});

afterEach(() => {
  try {
    expectNothingLeft();
    expect(chrome.leftOpen).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

describe("a window that opens well", () => {
  test("is there when its text, its caret and all answers are there", async () => {
    await open([], { scale: 2, width: 641, height: 480 });
    expect(chrome.journal).toEqual(whole(1));
    expect(chrome.options).toEqual([{ viewport: { width: 641, height: 480 }, deviceScaleFactor: 2 }]);
    expect(chrome.addresses).toEqual([ADDRESS]);
    expect(window?.shortcuts.undo).toBe("Control+z");
    expect(window?.complaints).toEqual([]);
  });

  test("needs no caret if it is another page with a slow renderer", async () => {
    await open([], { path: "test/chrome/slow.html" });
    expect(chrome.addresses).toEqual([`${ADDRESS}test/chrome/slow.html`]);
    expect(chrome.journal).toEqual(whole(1).filter((step) => step !== "1 .caret"));
  });
});

describe("a window whose files Chrome drops because the network has changed", () => {
  test("gets a second page if that was the document", async () => {
    await open([{ goto: lostDocument(DROPPED) }], { scale: 2, width: 641, path: "test/chrome/slow.html" });
    const second = whole(2).filter((step) => step !== "2 .caret");
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...second]);
    // The second page has the same size and address.
    expect(chrome.options[1]).toEqual(chrome.options[0]);
    expect(chrome.addresses[1]).toBe(chrome.addresses[0]);
    expect(window?.complaints).toEqual([]);
  });

  test("gets a second page if only the answer about the document tells it", async () => {
    const goto = () => Promise.reject(new Error(`page.goto: ${DROPPED} at ${ADDRESS}`));
    await open([{ goto }]);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...whole(2)]);
  });

  test.each(["goto", "#caret-text", ".caret", "frame"] as const)(
    "gets only one more page for many files at %s",
    async (step) => {
      await open([{ [step]: stuckAfter(dropped, dropped, dropped) }]);
      expect(chrome.journal).toEqual([...upTo(1, step), "1 close", ...whole(2)]);
      expect(window?.complaints).toEqual([]);
    },
  );

  test.each([`${GIVEN_UP}; maybe frame was detached?`, "Navigation failed because page was closed!"])(
    "gets a second page although the first one ends with: %s",
    async (end) => {
      await open([{ goto: stuckAfter(dropped), end }]);
      expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...whole(2)]);
    },
  );

  test("gets a second page when the driver's close aborts the pending document", async () => {
    await open([{ goto: stuckAfter(dropped), close: abortedDocument, end: GIVEN_UP }]);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...whole(2)]);
    expect(window?.complaints).toEqual([]);
  });

  test.each(["subresource", "subframe", "unknown frame"] as const)(
    "gets a second page when a %s request to the document URL aborts before close",
    async (source) => {
      const aborted = (page: FakePage) => page.loses("", GIVEN_UP, source);
      await open([{ goto: stuckAfter(aborted, dropped), end: GIVEN_UP }]);
      expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...whole(2)]);
      expect(window?.complaints).toEqual([]);
    },
  );

  test("gets a second page although the first one looks ready", async () => {
    let frames = 0;
    const frame = (page: FakePage) => {
      frames += 1;
      if (frames === 2) dropped(page);
    };
    await open([{ frame }]);
    expect(chrome.journal).toEqual([...whole(1), "1 close", ...whole(2)]);
  });

  test("gets a second page although a lost file makes the page throw", async () => {
    const plan = stuckAfter(
      (page) => page.loses("Bravura.woff2"),
      (page) => page.throws("NetworkError", "A network error occurred."),
      (page) => page.throws("TypeError", "Failed to fetch"),
      (page) => page.throws("TypeError", `Failed to fetch dynamically imported module: ${ADDRESS}a.ts`),
      (page) => page.loses("session", GIVEN_UP),
    );
    await open([{ ".caret": plan }]);
    expect(chrome.journal).toEqual([...upTo(1, ".caret"), "1 close", ...whole(2)]);
    expect(window?.complaints).toEqual([]);
  });

  test("gets a second page although the first one has written something harmless", async () => {
    const plan = stuckAfter(
      (page) => page.says("[vite] connecting...", "debug"),
      (page) => page.says("Download the React DevTools", "info"),
      dropped,
    );
    await open([{ "#caret-text": plan }]);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close", ...whole(2)]);
  });

  test("gets the second page only after the first one is closed", async () => {
    const { step, release } = held();
    const opening = open([{ goto: lostDocument(DROPPED), close: step }]);
    await idle();
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
    release();
    await opening;
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...whole(2)]);
  });

  test("hears nothing more of the first page", async () => {
    const late = () => dropped(page(1));
    await open([{ "#caret-text": stuckAfter(dropped) }, { goto: late, frame: late }]);
    late();
    await idle();
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close", ...whole(2)]);
    expect(window?.complaints).toEqual([]);
  });

  test("gets no third page", async () => {
    await open([{ goto: lostDocument(DROPPED) }, { "#caret-text": stuckAfter(dropped) }]);
    const first = [`${ADDRESS}: ${DROPPED}`, `page.goto: ${DROPPED} at ${ADDRESS}`];
    expect(told()).toEqual([`${ADDRESS}App.tsx: ${DROPPED}`, ON_THE_FIRST_PAGE, ...first]);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...upTo(2, "#caret-text"), "2 close"]);
  });

  test("tells of both pages, even if they have lost the same file", async () => {
    await open([{ goto: stuckAfter(dropped, dropped) }, { goto: stuckAfter(dropped) }]);
    const lost = `${ADDRESS}App.tsx: ${DROPPED}`;
    expect(told()).toEqual([lost, ON_THE_FIRST_PAGE, lost]);
  });
});

describe("a window with another fault", () => {
  test("gets no second page if the document cannot be loaded", async () => {
    await open([{ goto: lostDocument(REFUSED) }]);
    expect(error?.message).toContain(REFUSED);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
  });

  test.each([
    { schedule: "abort then drop on page one", order: [abortedDocument, dropped], attempt: 1 },
    { schedule: "drop then abort on page one", order: [dropped, abortedDocument], attempt: 1 },
    { schedule: "abort then drop on page two", order: [abortedDocument, dropped], attempt: 2 },
  ])("keeps a document abort that precedes the driver's close with $schedule", async ({ order, attempt }) => {
    const navigation = held();
    const close = held();
    const goto = async (page: FakePage) => {
      page.on("requestfailed", callerListener);
      for (const report of order) report(page);
      await navigation.step();
      throw navigationFailure(GIVEN_UP);
    };
    const mixed = { goto, close: close.step };
    const first = attempt === 2 ? [...upTo(1, "goto"), "1 close"] : [];
    const opening = open(attempt === 2 ? [{ goto: stuckAfter((page) => page.loses("first.css")) }, mixed] : [mixed]);
    const journal = [...first, ...upTo(attempt, "goto"), `${attempt} close`];
    try {
      await idle();
      expect(chrome.journal).toEqual(journal);
      expect(page(attempt).openQuestions).toBe(1);
      expect(page(attempt).isClosed).toBe(false);
      navigation.release();
      await idle();
      expect(page(attempt).openQuestions).toBe(0);
      expect(chrome.journal).toEqual(journal);
      expect(error).toBeUndefined();
    } finally {
      navigation.release();
      close.release();
      await opening;
    }

    expect(error?.cause).toMatchObject({ message: expect.stringContaining(GIVEN_UP) });
    expect(told().filter((line) => line.includes(GIVEN_UP))).toHaveLength(1);
    expect(told()).toContain(`${ADDRESS}App.tsx: ${DROPPED}`);
    if (attempt === 2) {
      expect(told().slice(-2)).toEqual([ON_THE_FIRST_PAGE, `${ADDRESS}first.css: ${DROPPED}`]);
      expect(told().indexOf(ON_THE_FIRST_PAGE)).toBeGreaterThan(told().indexOf(`${ADDRESS}App.tsx: ${DROPPED}`));
    }
    expect(window).toBeUndefined();
    expect(chrome.journal).toEqual(journal);
    expect(page(attempt).isClosed).toBe(true);
    expectOnlyCallerListener(page(attempt));
  });

  test("tells at once which file is missing", async () => {
    await open([{ "#caret-text": stuckAfter(refused) }]);
    expect(error?.message).toContain(`${ADDRESS}main.tsx`);
    expect(error?.message).toContain(REFUSED);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("tells at once what the page threw", async () => {
    await open([{ "#caret-text": stuckAfter((page) => page.throws("TypeError", "bars is not iterable")) }]);
    expect(error?.message).toContain("bars is not iterable");
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test.each(["page", "platform", "goto", "#caret-text", ".caret", "frame"] as const)(
    "tells at once what went wrong at %s",
    async (step) => {
      const reason = new Error("Chrome has crashed");
      await open([{ [step]: () => Promise.reject(reason) }]);
      expect(told()).toEqual(["Chrome has crashed"]);
      expect(error?.cause).toBe(reason);
      expect(chrome.journal).toEqual([...upTo(1, step), ...(step === "page" ? [] : ["1 close"])]);
    },
  );

  test.each(["goto", "#caret-text", ".caret", "frame"] as const)(
    "keeps the independent rejection when a request drops during %s",
    async (step) => {
      const fault = new Error(`The ${step} call failed`);
      await open([
        {
          [step]: (page: FakePage) => {
            dropped(page);
            throw fault;
          },
        },
      ]);
      expect(error?.cause).toBe(fault);
      expect(told()).toEqual([fault.message, `${ADDRESS}App.tsx: ${DROPPED}`]);
      expect(chrome.journal).toEqual([...upTo(1, step), "1 close"]);
    },
  );

  test("keeps a call rejection that arrives during close", async () => {
    const pending = held();
    const close = held();
    const fault = new Error("Chrome frame evaluation failed during close");
    const opening = open([
      {
        frame: async (page) => {
          dropped(page);
          await pending.step();
          throw fault;
        },
        close: close.step,
      },
    ]);
    await idle();
    expect(chrome.journal).toEqual([...upTo(1, "frame"), "1 close"]);
    pending.release();
    await idle();
    close.release();
    await opening;
    expect(error?.cause).toBe(fault);
    expect(told()).toEqual([fault.message, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.options).toHaveLength(1);
  });

  test("keeps a page crash during close even when the pending selector is cancelled", async () => {
    await open([{ "#caret-text": stuckAfter(dropped), close: (page) => page.emit("crash") }]);
    expect(told()[0]).toMatch(/crash/i);
    expect(told()).toContain(`${ADDRESS}App.tsx: ${DROPPED}`);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("keeps an independent page closure after a dropped request", async () => {
    await open([
      {
        "#caret-text": (page) => {
          page.on("requestfailed", callerListener);
          dropped(page);
          chrome.write(page, "external close");
          page.didClose();
          throw new Error("page.waitForSelector: Target page, context or browser has been closed");
        },
      },
    ]);
    expect(error?.cause).toMatchObject({ message: expect.stringMatching(/closed/i) });
    expect(told()[0]).toMatch(/closed/i);
    expect(told()).toContain(`${ADDRESS}App.tsx: ${DROPPED}`);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 external close", "1 close"]);
    expect(page(1).isClosed).toBe(true);
    expectOnlyCallerListener(page(1));
  });

  test("keeps the call rejection when a dropped request is reported after it", async () => {
    const fault = new Error("Screen reader lookup crashed");
    await open([{ "#caret-text": () => Promise.reject(fault), close: dropped }]);
    expect(error?.cause).toBe(fault);
    expect(told()).toEqual([fault.message, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("keeps the mixed failure on page two and the dropped request on page one", async () => {
    const fault = new Error("The second caret lookup failed");
    await open([
      { "#caret-text": stuckAfter(dropped) },
      {
        ".caret": (page) => {
          page.loses("Bravura.woff2");
          throw fault;
        },
      },
    ]);
    expect(error?.cause).toBe(fault);
    expect(told()).toEqual([
      fault.message,
      `${ADDRESS}Bravura.woff2: ${DROPPED}`,
      ON_THE_FIRST_PAGE,
      `${ADDRESS}App.tsx: ${DROPPED}`,
    ]);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close", ...upTo(2, ".caret"), "2 close"]);
  });

  const threwAlike = (page: FakePage) => page.throws("Error", "Failed to fetch the score");
  const warned = (page: FakePage) => page.says("the other fault", "warning");
  test.each([
    { name: "a refused file after them", happens: [dropped, refused], reason: REFUSED },
    { name: "a refused file before them", happens: [refused, dropped], reason: REFUSED },
    { name: "an exception after them", happens: [dropped, threw], reason: "the other fault" },
    { name: "an exception before them", happens: [threw, dropped], reason: "the other fault" },
    { name: "an exception in like words", happens: [dropped, threwAlike], reason: "Failed to fetch the score" },
    { name: "a message after them", happens: [dropped, said], reason: "the other fault" },
    { name: "a warning before them", happens: [warned, dropped], reason: "the other fault" },
  ])("gets no second page for dropped files with $name", async ({ happens, reason }) => {
    await open([{ "#caret-text": stuckAfter(...happens) }]);
    expect(told()[0]).toContain(reason);
    // The dropped file is told too. A message alone would not have ended the start.
    expect(told()).toContain(`${ADDRESS}App.tsx: ${DROPPED}`);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("gets no second page if files are dropped and the document is refused", async () => {
    const goto = (page: FakePage) => {
      dropped(page);
      throw new Error(`page.goto: ${REFUSED} at ${ADDRESS}`);
    };
    await open([{ goto }]);
    expect(error?.message).toContain(REFUSED);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
  });

  test("keeps a TypeError that only sounds like a failed fetch", async () => {
    const fault = new TypeError("Failed to fetch the score");
    await open([{ ".caret": stuckAfter(dropped, (page) => page.emit("pageerror", fault)) }]);
    expect(error?.cause).toBe(fault);
    expect(told()).toEqual([fault.message, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, ".caret"), "1 close"]);
  });

  test.each([
    { source: "the URL", message: `page.goto: ${REFUSED} at ${ADDRESS}?note=${DROPPED}` },
    {
      source: "the call log",
      message: `page.goto: ${REFUSED} at ${ADDRESS}\nCall log:\n  - navigating to "${ADDRESS}?note=${DROPPED}"`,
    },
  ])("gets no second page when only $source quotes the dropped request code", async ({ message }) => {
    const fault = new Error(message);
    await open([{ goto: () => Promise.reject(fault) }]);
    expect(error?.message).toContain(REFUSED);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
  });

  test("gets no second page when the request error text only quotes the reason", async () => {
    const reason = `${REFUSED} (earlier diagnostic: ${DROPPED})`;
    await open([{ "#caret-text": stuckAfter((page) => page.loses("main.tsx", reason)) }]);
    expect(told()[0]).toBe(`${ADDRESS}main.tsx: ${reason}`);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  const faults = [
    { name: "a refused file", happens: refused, reason: `${ADDRESS}main.tsx: ${REFUSED}` },
    { name: "an exception", happens: threw, reason: "the other fault" },
  ];
  test.each([...faults, { name: "a message", happens: said, reason: "the other fault" }])(
    "gets no second page if $name comes while the first one closes",
    async ({ happens, reason }) => {
      const close = (page: FakePage) => {
        happens(page);
        saidLater(page);
      };
      await open([{ goto: lostDocument(DROPPED), close }]);
      expect(told()[0]).toBe(reason);
      expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
    },
  );

  test.each(faults)("ends at once for $name on the second page and tells that first", async ({ happens, reason }) => {
    await open([{ goto: stuckAfter(dropped) }, { "#caret-text": stuckAfter(happens) }]);
    expect(told()[0]).toBe(reason);
    expect(told().slice(-2)).toEqual([ON_THE_FIRST_PAGE, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...upTo(2, "#caret-text"), "2 close"]);
  });

  test("tells the other fault of the second page before the file that it lost too", async () => {
    await open([{ goto: stuckAfter(dropped) }, { goto: stuckAfter(dropped, refused) }]);
    const lost = `${ADDRESS}App.tsx: ${DROPPED}`;
    const inConsole = `Failed to load resource: ${REFUSED}`;
    expect(told()).toEqual([`${ADDRESS}main.tsx: ${REFUSED}`, lost, inConsole, ON_THE_FIRST_PAGE, lost]);
  });

  test("gets ready and hands over the complaint if only the console tells a fault", async () => {
    await open([{ goto: said }]);
    expect(chrome.journal).toEqual(whole(1));
    expect(window?.complaints).toEqual(["the other fault"]);
  });

  test("gets no second page for the words of the reason alone", async () => {
    const words = `WebSocket connection failed: ${DROPPED}`;
    await open([{ goto: (page) => page.says(words) }]);
    expect(chrome.journal).toEqual(whole(1));
    expect(window?.complaints).toEqual([words]);

    await open([{ goto: stuckAfter((page) => page.throws("Error", words)) }]);
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close"]);
    expect(error?.message).toContain(words);
  });

  test("keeps a browser resource diagnostic when no request was reported dropped", async () => {
    const diagnostic = `Failed to load resource: ${DROPPED}`;
    await open([{ goto: (page) => page.says(diagnostic) }]);
    expect(chrome.journal).toEqual(whole(1));
    expect(window?.complaints).toEqual([diagnostic]);
  });

  test("keeps an application console error that quotes the code of a dropped request", async () => {
    const complaint = `Cannot draw the score after seeing ${DROPPED}`;
    await open([{ "#caret-text": stuckAfter(dropped, (page) => page.says(complaint)) }]);
    expect(told()).toEqual([complaint, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("keeps an application console error that copies the browser diagnostic", async () => {
    const complaint = `Failed to load resource: ${DROPPED}`;
    await open([{ "#caret-text": stuckAfter(dropped, (page) => page.says(complaint, "error", [complaint])) }]);
    expect(told()).toEqual([complaint, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });

  test("has a stack with its place in the check and with everything that the page told", async () => {
    const fault = new TypeError("bars is not iterable");
    fault.stack = `${fault}\n    at draw (${ADDRESS}Score.tsx:200:11)\n    at App (${ADDRESS}App.tsx:9:3)`;
    const fails = (page: FakePage) => {
      page.says(`the other fault\n    at Meters (${ADDRESS}Meters.tsx:20:5)`);
      page.emit("pageerror", fault);
      page.says("a later fault");
    };
    await open([{ "#caret-text": stuckAfter(fails) }]);
    expect(error?.cause).toBe(fault);
    // Vitest prints failures with the same stack only once, even if their causes differ.
    expect(error?.stack).toMatch(/^ +at .*chrome-startup\.test\.ts/m);
    expect(error?.stack).toContain("the other fault");
    expect(error?.stack).toContain(`draw (${ADDRESS}Score.tsx:200:11)`);
    // Vitest looks for a file for each line that begins with "at", and can fail on those of a page.
    expect(error?.stack).toContain(`Meters (${ADDRESS}Meters.tsx:20:5)`);
    expect(error?.stack).not.toMatch(/^ +at .*\.tsx/m);
  });

  test("tells its fault and that the page does not close", async () => {
    const close = (page: FakePage) => {
      page.on("requestfailed", callerListener);
      return Promise.reject(new Error("it does not close"));
    };
    await open([{ goto: lostDocument(REFUSED), close }]);
    expect(told()[0]).toContain(REFUSED);
    expect(told().at(-1)).toBe("it does not close");
    expect(page(1).isClosed).toBe(false);
    expectOnlyCallerListener(page(1));

    await open([{ goto: lostDocument(DROPPED) }, { goto: lostDocument(REFUSED), close }]);
    expect(told()[told().indexOf(ON_THE_FIRST_PAGE) - 1]).toBe("it does not close");
    expect(page(1).isClosed).toBe(true);
    expect(page(2).isClosed).toBe(false);
    expectOnlyCallerListener(page(2));

    // Without its end there is no second page.
    await open([{ goto: lostDocument(DROPPED), close }]);
    expect(error?.message).toContain("it does not close");
    expect(chrome.options).toHaveLength(1);
    expect(page(1).isClosed).toBe(false);
    expectOnlyCallerListener(page(1));
  });

  test("detaches its listeners when the browser refuses close with a selector pending", async () => {
    const pending = held();
    const opening = open([
      {
        "#caret-text": (page) => {
          page.on("requestfailed", callerListener);
          dropped(page);
          return pending.step();
        },
        close: () => Promise.reject(new Error("Browser refused close")),
      },
    ]);
    try {
      await idle();
      expect(error?.message).toContain("Browser refused close");
      expect(told()).toContain(`${ADDRESS}App.tsx: ${DROPPED}`);
      expect(page(1).openQuestions).toBe(1);
      expect(page(1).isClosed).toBe(false);
      expectOnlyCallerListener(page(1));
    } finally {
      pending.release();
      await opening;
      await idle();
    }
    expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close"]);
  });
});

describe("a window that does not get ready", () => {
  test.each(["platform", "goto", "#caret-text", "frame"] as const)("fails after 30 seconds at %s", async (step) => {
    void open([{ [step]: forever }]);
    await pass(29_999);
    expect(error).toBeUndefined();
    await pass(1);
    expect(error?.message).toContain("30 seconds");
    expect(chrome.journal).toEqual([...upTo(1, step), "1 close"]);
  });

  test("fails after 30 seconds if an answer is missing", async () => {
    void open([{ goto: (page) => void page.asks("session") }]);
    await pass(30_000);
    expect(error?.message).toContain("30 seconds");
    expect(chrome.journal).toContain("1 close");
  });

  test("fails after 5 seconds without a caret", async () => {
    void open([{ ".caret": forever }]);
    await pass(4999);
    expect(error).toBeUndefined();
    await pass(1);
    expect(error?.message).toContain("Timeout 5000ms exceeded");
    expect(chrome.journal).toEqual([...upTo(1, ".caret"), "1 close"]);
  });

  test("preserves the five-second caret timeout when a request drops in the same turn", async () => {
    void open([{ ".caret": forever, onCaretTimeout: dropped }]);
    await pass(4999);
    expect(error).toBeUndefined();
    await pass(1);
    expect(error?.cause).toMatchObject({ message: "page.waitForSelector: Timeout 5000ms exceeded." });
    expect(told()).toEqual(["page.waitForSelector: Timeout 5000ms exceeded.", `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.journal).toEqual([...upTo(1, ".caret"), "1 close"]);
  });

  test("tells with a missing caret what the page has said, but nothing twice", async () => {
    void open([{ ".caret": stuckAfter(said, said, saidLater, said) }]);
    await pass(5000);
    expect(told()).toEqual(["page.waitForSelector: Timeout 5000ms exceeded.", "the other fault", ...LATER]);
  });

  test("tells after 30 seconds what went wrong on both pages", async () => {
    void open([{ "#caret-text": stuckAfter(dropped) }, { "#caret-text": stuckAfter(said, saidLater) }]);
    await pass(30_000);
    expect(told()[0]).toContain("30 seconds");
    expect(told().slice(1)).toEqual(["the other fault", ...LATER, ON_THE_FIRST_PAGE, `${ADDRESS}App.tsx: ${DROPPED}`]);
    expect(chrome.options).toHaveLength(2);
  });

  test("closes a page that comes too late", async () => {
    const { step, release } = held();
    void open([{ page: step }]);
    await pass(30_000);
    expect(error?.message).toContain("30 seconds");
    expect(chrome.journal).toEqual(["1 page"]);
    release();
    await idle();
    expect(chrome.journal).toEqual(["1 page", "1 close"]);
  });

  test("observes a refused close on a late page without retrying", async () => {
    const creation = held();
    const lateClose = held();
    void open([
      {
        page: creation.step,
        close: async () => {
          await lateClose.step();
          throw new Error("Browser refused to close the late page");
        },
      },
    ]);
    await pass(30_000);
    expect(error?.message).toContain("30 seconds");
    creation.release();
    await idle();
    expect(chrome.journal).toEqual(["1 page", "1 close"]);
    lateClose.release();
    await idle();
    expect(chrome.journal).toEqual(["1 page", "1 close"]);
    expect(page(1).refusedClose).toBe(true);
    expect(page(1).isClosed).toBe(false);
    expect(page(1).eventNames()).toEqual([]);
  });

  test("does not mind a page that fails too late", async () => {
    const { step, release } = held();
    void open([{ page: () => step().then(() => Promise.reject(new Error("Chrome has crashed"))) }]);
    await pass(30_000);
    release();
    await idle();
    expect(error?.message).toContain("30 seconds");
  });

  test.each(["page", "goto", "#caret-text", "frame"] as const)(
    "has only the rest of the 30 seconds for the second page at %s",
    async (step) => {
      void open([{ "#caret-text": forever }, { [step]: forever }]);
      await pass(20_000);
      dropped(page(1));
      await pass(9999);
      expect(chrome.journal).toEqual([...upTo(1, "#caret-text"), "1 close", ...upTo(2, step)]);
      expect(error).toBeUndefined();
      await pass(1);
      expect(error?.message).toContain("30 seconds");
      // This tells why the time was too short.
      expect(told().slice(1)).toEqual([ON_THE_FIRST_PAGE, `${ADDRESS}App.tsx: ${DROPPED}`]);
      expect(chrome.options).toHaveLength(2);
    },
  );

  test("gets no third page if the second one has no caret after 5 seconds", async () => {
    void open([{ goto: lostDocument(DROPPED) }, { ".caret": forever }]);
    await pass(5000);
    expect(error?.message).toContain("Timeout 5000ms exceeded");
    expect(chrome.journal).toEqual([...upTo(1, "goto"), "1 close", ...upTo(2, ".caret"), "2 close"]);
  });

  test("waits 5 seconds for the end of a page and not longer", async () => {
    const { step, release } = held();
    void open([{ goto: lostDocument(REFUSED), close: step }]);
    await pass(4999);
    expect(error).toBeUndefined();
    await pass(1);
    expect(told()[0]).toContain(REFUSED);
    expect(told().at(-1)).toBe("the page does not close");
    release();
    await idle();
  });

  test("gets no second page if the first one does not close within 5 seconds", async () => {
    const { step, release } = held();
    void open([{ goto: lostDocument(DROPPED), close: step }]);
    await pass(4999);
    expect(error).toBeUndefined();
    await pass(1);
    expect(told().slice(0, 2)).toEqual(["the page does not close", `${ADDRESS}: ${DROPPED}`]);
    expect(chrome.options).toHaveLength(1);
    release();
    await idle();
  });

  test("fails after 30 seconds even if the first page is still closing", async () => {
    const { step, release } = held();
    const goto = async (page: FakePage) => {
      await new Promise((resolve) => setTimeout(resolve, 28_000));
      lostDocument(DROPPED)(page);
    };
    void open([{ goto, close: step }]);
    await pass(29_999);
    expect(chrome.journal).toContain("1 close");
    expect(error).toBeUndefined();
    await pass(1);
    expect(told()[0]).toContain("30 seconds");
    expect(told()).toContain(`${ADDRESS}: ${DROPPED}`);
    expect(chrome.options).toHaveLength(1);
    expect(vi.getTimerCount()).toBe(0);
    release();
    await idle();
  });

  test.each(["platform", "goto", "#caret-text", "frame"] as const)(
    "fails at 30 seconds with %s and close pending, and ignores their late success",
    async (step) => {
      const pending = held();
      const close = held();
      const opening = open([
        {
          [step]: (page: FakePage) => {
            page.on("requestfailed", callerListener);
            return pending.step();
          },
          close: close.step,
        },
      ]);
      const retired = [...upTo(1, step), "1 close"];
      try {
        await pass(29_999);
        expect(error).toBeUndefined();
        await pass(1);
        expect(error?.message).toContain("30 seconds");
        expect(page(1).isClosed).toBe(false);
        expectOnlyCallerListener(page(1));
        expect(chrome.journal).toEqual(retired);
        expect(vi.getTimerCount()).toBe(0);
        pending.release();
        await pass(3000);
        expect(chrome.journal).toEqual(retired);
        expect(page(1).openQuestions).toBe(0);
      } finally {
        pending.release();
        close.release();
        await opening;
        await idle();
      }
      expect(chrome.journal).toEqual(retired);
      expect(page(1).isClosed).toBe(true);
      expectOnlyCallerListener(page(1));
    },
  );

  test("fails at 30 seconds and preserves the fault that began retirement just before it", async () => {
    const pending = held();
    const close = held();
    const fault = new Error("Chrome failed to evaluate a frame");
    const opening = open([
      {
        frame: async (page) => {
          page.on("requestfailed", callerListener);
          await pending.step();
          throw fault;
        },
        close: close.step,
      },
    ]);
    const retired = [...upTo(1, "frame"), "1 close"];
    try {
      await pass(29_999);
      pending.release();
      await idle();
      expect(chrome.journal).toEqual(retired);
      expect(error).toBeUndefined();
      await pass(1);
      expect(told()).toContain(fault.message);
      expect(error?.message).toContain("30 seconds");
      expectOnlyCallerListener(page(1));
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      pending.release();
      close.release();
      await opening;
      await idle();
    }
    expect(chrome.journal).toEqual(retired);
    expect(page(1).isClosed).toBe(true);
  });
});

describe("an open window", () => {
  test("is never loaded again, and nothing that it complains about is hidden", async () => {
    await open();
    dropped(page(1));
    await idle();
    expect(chrome.journal).toEqual(whole(1));
    expect(window?.complaints).toEqual([`Failed to load resource: ${DROPPED}`]);
  });

  test("is a new one or complains if a file is lost just before", async () => {
    const pages: number[] = [];
    for (let moments = 0; moments <= 40; moments += 1) {
      let frames = 0;
      const frame = (page: FakePage) => {
        frames += 1;
        if (frames < 2) return;
        // This is so many moments after the last answer that the window waits for.
        void (async () => {
          for (let passed = 0; passed < moments; passed += 1) await undefined;
          dropped(page);
        })();
      };
      await open([{ frame }]);
      await idle();
      pages.push(chrome.pages.length);
      const isNew = chrome.pages.length === 2;
      expect(chrome.journal).toEqual(isNew ? [...whole(1), "1 close", ...whole(2)] : whole(1));
      expect(window?.complaints).toEqual(isNew ? [] : [`Failed to load resource: ${DROPPED}`]);
      expectNothingLeft();
    }
    // Both happen, so nothing is lost in between.
    expect([pages[0], pages.at(-1)]).toEqual([2, 1]);
  });
});
