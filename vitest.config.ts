import { defineConfig } from "vitest/config";

const globalSetup = ["apps/desktop/test/build-session.ts"];
const tests = (ending: string) =>
  ["apps/desktop/test", "packages/notation-adapter/test", "tests/renderer-comparison"].map(
    (at) => `${at}/**/*.${ending}`,
  );

export default defineConfig({
  test: {
    projects: [
      { test: { name: "unit", include: tests("test.ts"), globalSetup } },
      // These drive an installed Google Chrome.
      {
        test: {
          name: "chrome",
          include: tests("chrome.ts"),
          globalSetup,
          setupFiles: ["apps/desktop/test/chrome-setup.ts"],
          testTimeout: 60_000,
          hookTimeout: 60_000,
        },
      },
    ],
  },
});
