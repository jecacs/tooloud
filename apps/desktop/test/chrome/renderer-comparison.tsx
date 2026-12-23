import { createAlphaTabRenderer, loadNotationFonts } from "@too-loud/notation-adapter";
import { createRoot } from "react-dom/client";
import { App } from "../../src/App.tsx";
import { Editor } from "../../src/editor/editor.ts";
import { connect } from "../../src/session/port.ts";
import "../../src/styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");

const name = new URLSearchParams(location.search).get("renderer");
let createRenderer: typeof createAlphaTabRenderer;
if (name === "verovio") {
  const { createVerovioRenderer } = await import("../../../../tests/renderer-comparison/verovio.ts");
  const renderer = await createVerovioRenderer();
  createRenderer = () => renderer;
} else if (name === "alphaTab") {
  await loadNotationFonts();
  createRenderer = createAlphaTabRenderer;
} else {
  throw new Error(`Unknown comparison renderer: ${name}`);
}

createRoot(root).render(<App editor={new Editor(connect())} createRenderer={createRenderer} />);
