import { expect, test } from "vitest";
import { assertPageComplaints, consumeExpectedAbort, registerPageComplaints } from "./chrome-complaints.ts";
import { deferred } from "./guitar-test.ts";

test("late complaints fail only the test that owns the page", async () => {
  const shared = deferred<void>();
  const ready = deferred<void>();
  const page = (path: string, close = async () => {}) => ({
    url: () => `http://local/${path}`,
    isClosed: () => false,
    close,
  });
  const first: string[] = [];
  const second: string[] = [];
  const bad = assertPageComplaints(async () => {
    registerPageComplaints(page("first"), first);
    await ready.promise;
    registerPageComplaints(
      page("second", async () => {
        second.push("A late warning from another window of that test");
      }),
      second,
    );
    first.push("Uncaught TypeError: first window");
    shared.resolve();
  });
  const clean = assertPageComplaints(async () => {
    registerPageComplaints(page("clean"), []);
    ready.resolve();
    await shared.promise;
  });
  await expect(clean).resolves.toBeUndefined();
  await expect(bad).rejects.toThrow(
    "http://local/first: Uncaught TypeError: first window\nhttp://local/second: A late warning from another window of that test",
  );
});

test("only one intentional route diagnostic is consumed on the owning page", () => {
  const planned = "http://local/session";
  const expected = new Map([[planned, 1]]);
  const anotherPage = new Map<string, number>();
  const message = (url: string, text = "Failed to load resource: net::ERR_FAILED") => ({
    type: () => "error" as const,
    text: () => text,
    args: () => [],
    location: () => ({ url, line: 0, column: 0, lineNumber: 0, columnNumber: 0 }),
  });

  expect(consumeExpectedAbort(message("http://local/other"), expected)).toBe(false);
  expect(consumeExpectedAbort(message(planned, "A genuine exception"), expected)).toBe(false);
  expect(consumeExpectedAbort(message(planned), anotherPage)).toBe(false);
  expect(consumeExpectedAbort(message(planned), expected)).toBe(true);
  expect(consumeExpectedAbort(message(planned), expected)).toBe(false);
});

test("a requested abort with no matching console event fails its own test", async () => {
  const page = { url: () => "http://local", isClosed: () => false, close: () => Promise.resolve() };
  const expected = new Map([["http://local/session", 1]]);
  await expect(
    assertPageComplaints(() => {
      registerPageComplaints(page, [], expected);
      return Promise.resolve();
    }),
  ).rejects.toThrow("Missing 1 expected request abort diagnostic(s): http://local/session");
});
