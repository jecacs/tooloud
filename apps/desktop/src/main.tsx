import { loadNotationFonts } from "@too-loud/notation-adapter";
import { createRoot } from "react-dom/client";
import { connect } from "./session/port.ts";
import { DocumentDesk } from "./workspace/DocumentDesk.ts";
import { DocumentWindow } from "./workspace/DocumentWindow.tsx";
import "./styles.css";

const root = document.getElementById("root");
if (!root) throw new Error("the page has no root element");

// The menu of the native web view offers to reload the page, which would throw the score away.
if (import.meta.env.PROD) window.addEventListener("contextmenu", (event) => event.preventDefault());

// The renderer measures text, so the fonts have to be there first.
await loadNotationFonts();
const port = connect();
const desk = new DocumentDesk(port);
createRoot(root).render(<DocumentWindow desk={desk} port={port} />);
