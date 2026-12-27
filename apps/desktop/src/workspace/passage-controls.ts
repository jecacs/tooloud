import type { RefObject } from "react";
import { currentStop, type Editor, type EditorState, type PassageCommand } from "../editor/editor.ts";
import type { BarCommand } from "../session/protocol.ts";

export type EditPassageCommand = Extract<PassageCommand, "cut" | "copy" | "paste" | "clear">;

export function editPassageCommand(
  state: EditorState,
  command: BarCommand,
  beatClipboardPreferred: boolean,
): EditPassageCommand | null {
  if (state.range?.kind === "bars") return null;
  switch (command) {
    case "cut":
    case "copy":
      return command;
    case "paste":
      return state.range?.kind === "beats" || beatClipboardPreferred ? command : null;
    case "clear":
      return state.range?.kind === "beats" ? command : null;
    default:
      return null;
  }
}

/** An edit menu and its confirmation belong to one precise caret or range. */
export function samePassageTarget(before: EditorState, after: EditorState | null): boolean {
  if (
    !after ||
    before.page.score.session !== after.page.score.session ||
    before.page.score.revision !== after.page.score.revision ||
    before.page.staff !== after.page.staff ||
    before.page.voice !== after.page.voice ||
    before.range !== after.range ||
    before.view !== after.view ||
    before.selected !== after.selected ||
    before.string !== after.string ||
    before.place !== after.place
  ) {
    return false;
  }
  const a = currentStop(before);
  const b = currentStop(after);
  return a.measure === b.measure && a.onset === b.onset && a.event === b.event;
}

export interface PassageDrawing {
  readonly editor: Editor;
  readonly sheet: HTMLElement;
  readonly ready: (target: EditorState) => boolean;
}

/** Bind the mounted sheet while allowing its drawing gate to update during confirmation. */
export function passagePlacement(
  drawing: RefObject<PassageDrawing | null>,
  editor: Editor,
  source: EditorState,
): (target: EditorState) => boolean {
  const sheet = drawing.current?.sheet;
  return (target) => {
    const current = drawing.current;
    return (
      current !== null &&
      current.editor === editor &&
      current.sheet === sheet &&
      samePassageTarget(source, target) &&
      current.ready(target)
    );
  };
}
