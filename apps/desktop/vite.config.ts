import { type ChildProcessByStdio, spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import type { Readable, Writable } from "node:stream";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { type Connect, defineConfig, type Plugin } from "vite";

const crate = fileURLToPath(new URL("./session", import.meta.url));

/** One Rust session process. It answers one line for each line, in order. */
class Session {
  readonly #process: ChildProcessByStdio<Writable, Readable, null>;
  readonly #waiting: { resolve: (line: string) => void; reject: (error: Error) => void }[] = [];

  constructor(profile: "dev" | "release") {
    const cargo = ["run", "--quiet", "--locked", "--profile", profile, "--bin", "session-stdio"];
    this.#process = spawn("cargo", cargo, { cwd: crate, stdio: ["pipe", "pipe", "inherit"] });
    createInterface({ input: this.#process.stdout }).on("line", (line) => this.#waiting.shift()?.resolve(line));
    this.#process.on("exit", (code) => {
      for (const { reject } of this.#waiting.splice(0)) reject(new Error(`the Rust session ended with ${code}`));
    });
  }

  ask(line: string): Promise<string> {
    return new Promise((resolve, reject) => {
      if (this.#process.exitCode !== null) return reject(new Error("the Rust session has ended"));
      this.#waiting.push({ resolve, reject });
      this.#process.stdin.write(`${line}\n`);
    });
  }

  end(): void {
    this.#process.stdin.end();
  }
}

/**
 * Lets a browser use the real Rust session, in development and in a preview of
 * the built window. Each page load gets a process of its own. The built window
 * itself contains nothing of this.
 */
function sessionPreview(): Plugin {
  const sessions = new Map<string, Session>();
  const end = () => {
    for (const session of sessions.values()) session.end();
  };
  const answer = (profile: "dev" | "release"): Connect.NextHandleFunction => {
    return (request, response) => {
      const client = String(request.headers["x-client"]);
      let body = "";
      request.setEncoding("utf8");
      request.on("data", (part: string) => {
        body += part;
      });
      request.on("end", async () => {
        const session = sessions.get(client) ?? new Session(profile);
        sessions.set(client, session);
        // A reloaded page never comes back, so only the latest ones stay.
        for (const [old, session] of [...sessions].slice(0, -16)) {
          session.end();
          sessions.delete(old);
        }
        try {
          const line = await session.ask(body.replaceAll("\n", " "));
          response.setHeader("content-type", "application/json");
          response.end(line);
        } catch (error) {
          sessions.delete(client);
          response.statusCode = 502;
          response.end(String(error));
        }
      });
    };
  };
  return {
    name: "session-preview",
    configureServer(server) {
      server.middlewares.use("/session", answer("dev"));
      server.httpServer?.on("close", end);
    },
    configurePreviewServer(server) {
      server.middlewares.use("/session", answer("release"));
      server.httpServer.on("close", end);
    },
  };
}

/** Texts that must travel with the window and that the list of packages leaves out. */
function rendererNotices(): Plugin {
  const font = fileURLToPath(import.meta.resolve("@coderline/alphatab/font/Bravura-OFL.txt"));
  // The script begins with the condition about the visible credit and the libraries inside of alphaTab.
  const script = readFileSync(join(dirname(font), "../alphaTab.core.mjs"), "utf8");
  const notices = {
    "Bravura-OFL.txt": readFileSync(font, "utf8"),
    "alphaTab-notice.txt": `${script.slice(0, script.indexOf("*/") + 2)}\n`,
  };
  return {
    name: "renderer-notices",
    generateBundle() {
      for (const [fileName, source] of Object.entries(notices)) {
        this.emitFile({ type: "asset", fileName, source });
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), sessionPreview(), rendererNotices()],
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  // The built window allows no data: addresses, so every asset stays a file.
  build: {
    target: "es2022",
    assetsInlineLimit: 0,
    chunkSizeWarningLimit: 4000,
    license: { fileName: "licenses.md" },
  },
});
