import { execFileSync } from "node:child_process";
import { SESSION } from "./rust.ts";

/** Builds the Rust session once, so that no test waits for a compiler. */
export default function setup(): void {
  execFileSync("cargo", ["build", "--quiet", "--locked", "--bin", "session-stdio"], { cwd: SESSION, stdio: "inherit" });
}
