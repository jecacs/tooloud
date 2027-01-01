import { AsyncLocalStorage } from "node:async_hooks";
import type { ConsoleMessage, Page } from "playwright-core";

type TestPage = Pick<Page, "url" | "isClosed" | "close">;

interface PageComplaints {
  readonly page: TestPage;
  readonly complaints: readonly string[];
  readonly sources: readonly string[];
  readonly pendingAborts: ReadonlyMap<string, number> | undefined;
}

const current = new AsyncLocalStorage<PageComplaints[]>();

/** One collector per test invocation, including concurrent invocations. */
export async function assertPageComplaints(runTest: () => Promise<void>): Promise<void> {
  const pages: PageComplaints[] = [];
  await current.run(pages, async () => {
    const errors: unknown[] = [];
    try {
      await runTest();
    } catch (error) {
      errors.push(error);
    }
    const closed = await Promise.allSettled(pages.map(({ page }) => (page.isClosed() ? undefined : page.close())));
    const details = pages.flatMap(({ page, complaints, pendingAborts, sources }) => [
      ...complaints.map((message, index) => `${sources[index] ?? page.url()}: ${message}`),
      ...Array.from(
        pendingAborts ?? [],
        ([url, count]) => `Missing ${count} expected request abort diagnostic(s): ${url}`,
      ),
    ]);
    for (const result of closed) {
      if (result.status === "rejected") details.push(String(result.reason));
    }
    if (details.length) errors.push(new Error(`Browser page complaints\n${details.join("\n")}`));
    if (errors.length === 1) throw errors[0];
    if (errors.length > 1) throw new AggregateError(errors, "Browser test and cleanup failed.");
  });
}

export function registerPageComplaints(
  page: TestPage,
  complaints: readonly string[],
  pendingAborts?: ReadonlyMap<string, number>,
  sources: readonly string[] = [],
) {
  current.getStore()?.push({ page, complaints, pendingAborts, sources });
}

export function isBrowserComplaint(message: ConsoleMessage) {
  return ["error", "warning"].includes(message.type());
}

/** Match the generated console diagnostic for a deliberately aborted test route. */
export function consumeExpectedAbort(
  message: Pick<ConsoleMessage, "type" | "text" | "args" | "location">,
  expected: Map<string, number>,
): boolean {
  if (
    message.type() !== "error" ||
    message.text() !== "Failed to load resource: net::ERR_FAILED" ||
    message.args().length !== 0
  ) {
    return false;
  }
  const { url } = message.location();
  const remaining = expected.get(url);
  if (!remaining) return false;
  if (remaining === 1) expected.delete(url);
  else expected.set(url, remaining - 1);
  return true;
}
