import type { Editor, EditorState } from "../editor/editor.ts";
import { GlobalView } from "./GlobalView.tsx";
import { Inspector } from "./Inspector.tsx";
import type { ActivateTrack } from "./TrackButtons.tsx";
import "./panels.css";

export interface PanelProps {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly focusScore: () => void;
  readonly activateTrack: ActivateTrack;
}

export { GlobalView, Inspector };
