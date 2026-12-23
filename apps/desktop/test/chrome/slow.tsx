/** The real window with a renderer that finishes only when the test says so. */
import { createAlphaTabRenderer, loadNotationFonts } from "@too-loud/notation-adapter";
import { createRoot } from "react-dom/client";
import { App } from "../../src/App.tsx";
import { Editor } from "../../src/editor/editor.ts";
import { connect } from "../../src/session/port.ts";
import "../../src/styles.css";

declare global {
  interface Window {
    /** Every layout in the order of the requests. Calling one finishes it, well or with an error. */
    layouts: ((error?: string) => void)[];
  }
}

window.layouts = [];
const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");

const createRenderer: typeof createAlphaTabRenderer = () => {
  const renderer = createAlphaTabRenderer();
  return {
    async layout(request) {
      const error = await new Promise<string | undefined>((resolve) => window.layouts.push(resolve));
      if (error) throw new Error(error);
      return renderer.layout(request);
    },
    dispose: () => renderer.dispose(),
  };
};

await loadNotationFonts();
createRoot(root).render(<App editor={new Editor(connect())} createRenderer={createRenderer} />);
