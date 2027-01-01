/** The real window with a renderer that finishes only when the test says so. */
import { createAlphaTabRenderer, loadNotationFonts } from "@too-loud/notation-adapter";
import { createRoot } from "react-dom/client";
import { connect } from "../../src/session/port.ts";
import { DocumentDesk } from "../../src/workspace/DocumentDesk.ts";
import { DocumentWindow } from "../../src/workspace/DocumentWindow.tsx";
import "../../src/styles.css";

declare global {
  interface Window {
    deskLayouts: {
      session: string;
      revision: string;
      completed: boolean;
      finish: () => void;
    }[];
  }
}

window.deskLayouts = [];
const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");

const createRenderer: typeof createAlphaTabRenderer = () => {
  return {
    async layout(request) {
      let finish = () => {};
      const allowed = new Promise<void>((resolve) => {
        finish = resolve;
      });
      const draw = {
        session: request.score.session,
        revision: request.score.revision,
        completed: false,
        finish,
      };
      window.deskLayouts.push(draw);
      await allowed;
      // Model a renderer that can finish its already-issued layout even after
      // the Stage has been disposed. Stage still owns whether it is painted.
      const renderer = createAlphaTabRenderer();
      try {
        return await renderer.layout(request);
      } finally {
        draw.completed = true;
        renderer.dispose();
      }
    },
    dispose: () => {},
  };
};

await loadNotationFonts();
const port = connect();
createRoot(root).render(<DocumentWindow desk={new DocumentDesk(port)} port={port} createRenderer={createRenderer} />);
