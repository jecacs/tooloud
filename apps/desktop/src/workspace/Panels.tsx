import type { Editor, EditorState } from "../editor/editor.ts";
import { GlobalView } from "./GlobalView.tsx";
import { Inspector as ScoreInspector } from "./Inspector.tsx";
import "./panels.css";

export interface PanelProps {
  readonly editor: Editor;
  readonly state: EditorState;
  readonly focusScore: () => void;
}

export function Inspector({ state }: PanelProps) {
  return <ScoreInspector state={state} />;
}

export { GlobalView };
