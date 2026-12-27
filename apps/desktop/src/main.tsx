import { loadNotationFonts } from "@too-loud/notation-adapter";
import { createRoot } from "react-dom/client";
import { App } from "./App.tsx";
import { BarDurationCheck } from "./editor/BarDurationCheck.tsx";
import { Editor } from "./editor/editor.ts";
import { connect } from "./session/port.ts";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");

// The menu of the native web view offers to reload the page, which would throw the score away.
if (import.meta.env.PROD) window.addEventListener("contextmenu", (event) => event.preventDefault());

// The renderer measures text, so the fonts have to be there first.
await loadNotationFonts();
const port = connect();
const editor = new Editor(port);
createRoot(root).render(
  <>
    <App editor={editor} />
    <BarDurationCheck editor={editor} port={port} />
  </>,
);
