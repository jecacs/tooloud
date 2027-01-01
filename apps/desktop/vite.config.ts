import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import react from "@vitejs/plugin-react";
import { type Connect, defineConfig, type Plugin } from "vite";
import { PreviewBusy, PreviewSessions, Session } from "./preview-session.ts";

const crate = fileURLToPath(new URL("./session", import.meta.url));
const importLimit = 96 * 1024;
const sessionLimit = 8 * 1024 * 1024;
type Profile = "dev" | "release";

function buildSession(profile: Profile): Promise<void> {
  const cargo = ["build", "--quiet", "--locked", "--offline", "--profile", profile, "--bins"];
  return new Promise((resolve, reject) => {
    const build = spawn("cargo", cargo, { cwd: crate, stdio: "inherit" });
    build.once("error", reject);
    build.once("exit", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`the Rust session build ended with ${code}`));
    });
  });
}

function startSession(profile: Profile): Session {
  const directory = profile === "dev" ? "debug" : profile;
  const program = join(crate, "target", directory, "session-stdio");
  const env = { ...process.env };
  delete env.TOO_LOUD_PREVIEW_EXPORTS;
  return new Session(
    spawn(program, ["--preview-namespace", randomUUID()], {
      cwd: crate,
      env,
      stdio: ["pipe", "pipe", "inherit"],
    }),
  );
}

/**
 * Lets a browser use the real Rust session, in development and in a preview of
 * the built window. Each page load gets a process of its own. The built window
 * itself contains nothing of this.
 */
export function sessionPreview({ build = buildSession, start = startSession } = {}): Plugin {
  const sessions = new PreviewSessions();
  const builds = new Map<Profile, Promise<void>>();
  const end = () => {
    void sessions.end();
  };
  const answer = (profile: Profile, importing: boolean): Connect.NextHandleFunction => {
    return (request, response) => {
      const client = request.headers["x-client"];
      if (request.method !== "POST" || typeof client !== "string" || client.length === 0 || client.length > 128) {
        response.statusCode = 400;
        response.end("The session request has invalid headers.");
        return;
      }
      const limit = importing ? importLimit : sessionLimit;
      const body: Buffer[] = [];
      let total = 0;
      let denied = false;
      request.on("data", (part: Buffer) => {
        if (denied) return;
        total += part.length;
        if (total > limit) {
          denied = true;
          body.length = 0;
          response.statusCode = 413;
          response.end("The session request exceeds the transport limit.");
          return;
        }
        body.push(part);
      });
      request.on("end", async () => {
        if (denied) return;
        let line: string;
        try {
          line = new TextDecoder("utf-8", { fatal: true }).decode(Buffer.concat(body, total));
        } catch {
          response.statusCode = 400;
          response.end("The session request is not UTF-8.");
          return;
        }
        try {
          let built = builds.get(profile);
          if (!built) {
            built = build(profile).catch((error) => {
              builds.delete(profile);
              throw error;
            });
            builds.set(profile, built);
          }
          await built;
          if (response.destroyed) return;
          const prefix = importing ? "import " : "";
          const result = await sessions.ask(client, prefix + line.replaceAll("\n", " "), () => start(profile));
          if (response.destroyed) return;
          response.setHeader("content-type", "application/json");
          response.end(result);
        } catch (error) {
          if (response.destroyed) return;
          response.statusCode = error instanceof PreviewBusy ? 429 : 502;
          response.end(error instanceof PreviewBusy ? error.message : String(error));
        }
      });
    };
  };
  return {
    name: "session-preview",
    configureServer(server) {
      server.middlewares.use("/session/import", answer("dev", true));
      server.middlewares.use("/session", answer("dev", false));
      server.httpServer?.on("close", end);
    },
    configurePreviewServer(server) {
      server.middlewares.use("/session/import", answer("release", true));
      server.middlewares.use("/session", answer("release", false));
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
