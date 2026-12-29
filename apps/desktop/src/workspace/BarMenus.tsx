import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { barTarget, currentStop, type Editor, type EditorState } from "../editor/editor.ts";
import { isMac } from "../editor/keys.ts";
import type { BarCommand, BarInsertion } from "../session/protocol.ts";
import { command } from "./Frame.tsx";
import { InsertBarsDialog, type InsertPlacement } from "./InsertBarsDialog.tsx";
import {
  type EditPassageCommand,
  editPassageCommand,
  type PassageDrawing,
  passagePlacement,
  samePassageTarget,
} from "./passage-controls.ts";
import "./bar-menu.css";

const EDIT = [
  { id: "cut", label: "Cut", hint: `${command}X` },
  { id: "copy", label: "Copy", hint: `${command}C` },
  { id: "paste", label: "Paste", hint: `${command}V` },
  { id: "pasteInsert", label: "Paste before", hint: isMac ? "⇧⌘V" : "Ctrl+Shift+V" },
  { id: "duplicate", label: "Duplicate", hint: `${command}D` },
  { id: "clear", label: "Clear contents", hint: "Delete" },
] as const;

const WHOLE_BAR_TRANSFERS = [
  { id: "cut", label: "Cut bars", hint: isMac ? "⇧⌘X" : "Ctrl+Shift+X", wholeBars: true },
  { id: "copy", label: "Copy bars", hint: isMac ? "⇧⌘C" : "Ctrl+Shift+C", wholeBars: true },
] as const;

const BAR = [
  { id: "insertBefore", label: "Insert bar before", hint: isMac ? "" : "Insert" },
  { id: "insertAfter", label: "Insert bar after", hint: "" },
  { id: "chooseInsert", label: "Insert bars…", hint: "" },
  { id: "delete", label: "Delete bars", hint: isMac ? "⌃−" : "Ctrl+Delete" },
] as const;

type Item = {
  readonly id: BarCommand | "chooseInsert";
  readonly label: string;
  readonly hint: string;
  readonly wholeBars?: boolean;
};
const EDIT_AT_CARET: readonly Item[] = [...EDIT, ...WHOLE_BAR_TRANSFERS];

const TITLES = ["Edit", "Bar"] as const;
type Title = (typeof TITLES)[number];

export type BarDrawingGate = (target: EditorState | null) => boolean;

export interface MeasureContext {
  readonly state: EditorState;
  readonly from: HTMLElement;
  readonly x: number;
  readonly y: number;
  /** A pointer context can act on its verified visible selection while the old caret is out of sight. */
  readonly drawingGate?: BarDrawingGate;
}

type Menu = { readonly kind: Title | "Measure"; readonly from: HTMLElement; readonly x: number; readonly y: number };

interface InsertChoice {
  readonly editor: Editor;
  readonly source: EditorState;
  readonly target: NonNullable<ReturnType<typeof barTarget>>;
  readonly stillActive: () => boolean;
  readonly placed: BarDrawingGate;
}

export const sameBarTarget = (before: EditorState, after: EditorState | null) =>
  before.page.score.session === after?.page.score.session &&
  before.page.score.revision === after.page.score.revision &&
  before.page.staff === after.page.staff &&
  before.range === after.range &&
  (before.range || currentStop(before).measure === currentStop(after).measure);

export const chooserOpen = (editor: Editor, state: EditorState | null) =>
  !state ||
  Boolean(state.barDecision || (state.problem && state.problem.kind !== "refused") || editor.project().prompt) ||
  Boolean(document.querySelector(".import-review"));

export const scoreDialogOpen = (editor: Editor, state: EditorState | null) =>
  chooserOpen(editor, state) || Boolean(document.querySelector("dialog[open]"));

/** Give an unanswered action's Enter key back to its sheet while the originating focus still belongs to it. */
export function withPassageRecoveryFocus(
  editor: Editor,
  drawing: RefObject<PassageDrawing | null>,
  run: (onRetryReady?: () => void) => Promise<void>,
): Promise<void> {
  const initial = drawing.current;
  if (!initial || initial.editor !== editor) return run();
  const { sheet } = initial;
  const doc = sheet.ownerDocument;
  const origin = doc.activeElement;
  let owned = true;
  const retire = () => {
    owned = false;
    doc.removeEventListener("pointerdown", retire, true);
    doc.removeEventListener("focusin", moved, true);
    doc.defaultView?.removeEventListener("blur", retire);
  };
  const moved = ({ target }: FocusEvent) => {
    if (target !== origin && target !== doc.body) retire();
  };
  doc.addEventListener("pointerdown", retire, true);
  doc.addEventListener("focusin", moved, true);
  doc.defaultView?.addEventListener("blur", retire);
  return run(() => {
    const current = drawing.current;
    const focused = doc.activeElement;
    if (
      owned &&
      current?.editor === editor &&
      current.sheet === sheet &&
      sheet.isConnected &&
      !sheet.closest("[inert]") &&
      doc.hasFocus() &&
      (focused === origin || focused === doc.body) &&
      !scoreDialogOpen(editor, editor.state())
    ) {
      sheet.focus({ preventScroll: true });
    }
  }).finally(retire);
}

function usePassageCommand(editor: Editor, command: EditPassageCommand): boolean {
  return useSyncExternalStore(editor.subscribeBeatAvailability, () => editor.canPassage(command));
}

/** A menu binds its choices to the opening score and exact editing target. */
export function BarMenus({
  editor,
  state,
  context,
  clearContext,
  drawingGate,
  passageDrawing,
  passageReady,
  captureActivation,
  focusScore,
  editingBlocked = false,
  blocked = false,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly context: MeasureContext | null;
  readonly clearContext: () => void;
  readonly drawingGate: RefObject<BarDrawingGate | null>;
  readonly passageDrawing: RefObject<PassageDrawing | null>;
  readonly passageReady: boolean;
  readonly captureActivation: () => () => boolean;
  readonly focusScore: () => void;
  readonly editingBlocked?: boolean;
  readonly blocked?: boolean;
}) {
  const [toolbar, setToolbar] = useState<{ source: EditorState; menu: Menu; bottom: boolean } | null>(null);
  const [insert, setInsert] = useState<InsertChoice | null>(null);
  const [active, setActive] = useState(0);
  const popup = useRef<HTMLDivElement>(null);
  const titles = useRef(new Map<Title, HTMLButtonElement>());
  const opened = context
    ? { source: context.state, menu: { kind: "Measure", from: context.from, x: context.x, y: context.y } as const }
    : toolbar;
  const source = opened?.source;
  const beatBlocked = useSyncExternalStore(editor.subscribeBeatAvailability, editor.beatCommandsBlocked);
  const beatClipboardPreferred = useSyncExternalStore(editor.subscribeBeatAvailability, () =>
    editor.hasPassageClipboard(),
  );
  const barPasteReady = useSyncExternalStore(editor.subscribeBeatAvailability, () => editor.canPasteBars());
  const canPassage = {
    cut: usePassageCommand(editor, "cut"),
    copy: usePassageCommand(editor, "copy"),
    paste: usePassageCommand(editor, "paste"),
    clear: usePassageCommand(editor, "clear"),
  };
  const titleEnabled = (title: Title) =>
    Boolean(
      !blocked &&
        state &&
        (title !== "Bar" || !state.page.score.nonlinearForm) &&
        (state.range?.kind === "beats" ? title === "Edit" && passageReady : !beatBlocked && !editingBlocked),
    );
  const canUse =
    !blocked &&
    !insert &&
    (context
      ? !beatBlocked && (context.drawingGate ? context.drawingGate(state) : !editingBlocked)
      : toolbar && toolbar.menu.kind !== "Measure" && titleEnabled(toolbar.menu.kind));
  const sameTarget = opened?.menu.kind === "Edit" ? samePassageTarget : sameBarTarget;
  const menu = canUse && opened && sameTarget(opened.source, state) && !chooserOpen(editor, state) ? opened.menu : null;
  const items: readonly Item[] =
    menu?.kind === "Edit"
      ? state?.range?.kind === "bars"
        ? EDIT
        : EDIT_AT_CARET
      : menu?.kind === "Bar"
        ? BAR
        : [...EDIT, ...BAR];
  const itemCount = items.length;
  const bottom = !context && Boolean(toolbar?.bottom);

  function close(restore: boolean) {
    clearContext();
    setToolbar(null);
    if (restore) menu?.from.focus({ preventScroll: true });
  }

  function openTitle(kind: Title, from: HTMLButtonElement, bottom = false) {
    const source = editor.state();
    if (!source || !titleEnabled(kind) || scoreDialogOpen(editor, source)) return;
    const placed = source.range?.kind === "beats" ? passageDrawing.current?.ready : drawingGate.current;
    if (!placed?.(source)) {
      close(true);
      return;
    }
    const box = from.getBoundingClientRect();
    clearContext();
    setToolbar({ source, menu: { kind, from, x: box.left, y: box.bottom }, bottom });
  }

  // biome-ignore lint/correctness/useExhaustiveDependencies: a retired binding is discarded before it can reactivate
  useLayoutEffect(() => {
    if (opened && !menu) {
      if (!chooserOpen(editor, state) && document.activeElement === document.body) {
        opened.menu.from.focus({ preventScroll: true });
      }
      close(false);
    }
  }, [menu, opened]);

  useLayoutEffect(() => {
    if (insert && (blocked || beatBlocked || editor !== insert.editor || !insert.stillActive())) setInsert(null);
  }, [insert, blocked, beatBlocked, editor]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the menu element is focused only on opening or changing menus
  useLayoutEffect(() => {
    if (!popup.current) return;
    const index = bottom ? itemCount - 1 : 0;
    setActive(index);
    popup.current.querySelectorAll("button")[index]?.focus({ preventScroll: true });
  }, [context, toolbar, bottom, itemCount]);

  const kind = menu?.kind;
  const menuX = menu?.x;
  const menuY = menu?.y;
  // biome-ignore lint/correctness/useExhaustiveDependencies: the overlay is positioned and dismissed for each opening
  useLayoutEffect(() => {
    const element = popup.current;
    if (!element || menuX === undefined || menuY === undefined) return;
    const { innerWidth, innerHeight } = window;
    const x = Math.max(4, Math.min(menuX, innerWidth - element.offsetWidth - 4));
    const lastTop = innerHeight - element.offsetHeight - 4;
    const y = Math.max(4, menuY <= lastTop ? menuY : Math.min(lastTop, menuY - element.offsetHeight));
    element.style.left = `${x}px`;
    element.style.top = `${y}px`;
    function outside(event: Event) {
      if (event.target instanceof Node && !element?.contains(event.target) && !isTitle(event.target)) {
        const wasFocused = element?.contains(document.activeElement);
        close(event.type === "pointerdown" && Boolean(wasFocused));
      }
    }
    const resize = () => close(true);
    const isTitle = (target: Node) => Array.from(titles.current.values()).some((button) => button.contains(target));
    window.addEventListener("pointerdown", outside);
    window.addEventListener("focusin", outside);
    window.addEventListener("resize", resize);
    return () => {
      window.removeEventListener("pointerdown", outside);
      window.removeEventListener("focusin", outside);
      window.removeEventListener("resize", resize);
    };
  }, [kind, menuX, menuY]);

  function use(item: Item, passage: EditPassageCommand | null) {
    const live = editor.state();
    if (!live || !source || !menu?.from.isConnected || !sameTarget(source, live) || scoreDialogOpen(editor, live)) {
      close(true);
      return;
    }
    if (item.id === "chooseInsert") {
      const pointerGate = context?.drawingGate;
      const gate = pointerGate ?? drawingGate.current;
      const target = barTarget(live);
      if (!target || editor.beatCommandsBlocked() || !gate?.(live)) return;
      const stillActive = captureActivation();
      const current = (candidate: EditorState | null) =>
        stillActive() &&
        menu.from.isConnected &&
        candidate?.page.voice === live.page.voice &&
        sameBarTarget(live, candidate) &&
        (pointerGate !== undefined || drawingGate.current === gate);
      const placed = (candidate: EditorState | null) =>
        current(candidate) && !scoreDialogOpen(editor, candidate) && gate(candidate);
      close(true);
      setInsert({ editor, source: live, target, stillActive, placed });
      return;
    }
    const currentPassage =
      menu.kind === "Edit" && !item.wholeBars ? editPassageCommand(live, item.id, editor.hasPassageClipboard()) : null;
    close(true);
    if (passage !== currentPassage) return;
    if (passage) {
      const placed = passagePlacement(passageDrawing, editor, source);
      if (placed(live) && editor.canPassage(passage)) {
        void withPassageRecoveryFocus(editor, passageDrawing, (onRetryReady) =>
          editor.passage(passage, placed, onRetryReady),
        );
      }
    } else {
      const gate = context?.drawingGate ?? drawingGate.current;
      if (live.page.score.nonlinearForm || editor.beatCommandsBlocked() || !gate?.(live)) return;
      editor.setFollowing(false);
      void editor.bars(item.id);
    }
  }

  function applyInsert(choice: InsertChoice, placement: InsertPlacement, options: BarInsertion) {
    setInsert(null);
    if (
      choice.editor !== editor ||
      !choice.stillActive() ||
      blocked ||
      editor.state()?.page.score.nonlinearForm ||
      editor.beatCommandsBlocked()
    )
      return;
    if (choice.placed(editor.state())) focusScore();
    void editor.bars(placement, { options, placed: choice.placed });
  }

  function menuKey(event: KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    let target: number;
    switch (event.key) {
      case "Escape":
        event.preventDefault();
        close(true);
        return;
      case "Tab":
        close(true);
        return;
      case "ArrowLeft":
      case "ArrowRight": {
        if (menu?.kind === "Measure") return;
        event.preventDefault();
        const next = menu?.kind === "Bar" ? "Edit" : "Bar";
        const button = titles.current.get(next);
        if (button) openTitle(next, button);
        return;
      }
      case "ArrowDown":
        target = (active + 1) % itemCount;
        break;
      case "ArrowUp":
        target = (active + itemCount - 1) % itemCount;
        break;
      case "Home":
        target = 0;
        break;
      case "End":
        target = itemCount - 1;
        break;
      default:
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
        return;
    }
    event.preventDefault();
    setActive(target);
    popup.current?.querySelectorAll("button")[target]?.focus();
  }

  return (
    <>
      <nav className="bar-titles" aria-label="Score menus">
        {TITLES.map((title) => (
          <button
            key={title}
            ref={(button) => {
              if (button) titles.current.set(title, button);
              else titles.current.delete(title);
            }}
            type="button"
            aria-haspopup="menu"
            aria-expanded={menu?.kind === title}
            aria-controls={menu?.kind === title ? "score-commands" : undefined}
            disabled={!titleEnabled(title)}
            onClick={(event) => {
              if (menu?.kind === title) close(true);
              else openTitle(title, event.currentTarget);
            }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
              if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                openTitle(title, event.currentTarget, event.key === "ArrowUp");
              } else if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
                event.preventDefault();
                const next = title === "Edit" ? "Bar" : "Edit";
                titles.current.get(next)?.focus();
              } else if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
            }}
          >
            {title}
          </button>
        ))}
      </nav>
      {menu && (
        <div
          ref={popup}
          id="score-commands"
          className="bar-menu"
          role="menu"
          aria-label={menu.kind === "Measure" ? "Measure actions" : menu.kind}
          onKeyDown={menuKey}
        >
          {items.map((item, index) => {
            const { id, wholeBars } = item;
            const clearAtCaret = menu.kind === "Edit" && id === "clear" && state?.range === null;
            const label = clearAtCaret ? "Clear bar contents" : item.label;
            const hint = clearAtCaret ? "" : item.hint;
            const passage =
              menu.kind === "Edit" && state && !wholeBars && id !== "chooseInsert"
                ? editPassageCommand(state, id, beatClipboardPreferred)
                : null;
            const formBlocked = !passage && Boolean(state?.page.score.nonlinearForm);
            const unavailable = passage
              ? !passageReady || !canPassage[passage]
              : formBlocked || beatBlocked || ((id === "paste" || id === "pasteInsert") && !barPasteReady);
            const action =
              !passage && id !== "chooseInsert" && state && state.page.score.parts.length > 1
                ? `${label} on all tracks`
                : label;
            const key = wholeBars ? `${id}-bars` : id;
            return (
              <button
                key={key}
                type="button"
                role="menuitem"
                aria-label={action}
                aria-describedby={hint ? `score-key-${key}` : undefined}
                aria-description={
                  formBlocked ? "Whole-bar commands require a score in written playback order" : undefined
                }
                aria-disabled={unavailable || undefined}
                tabIndex={active === index ? 0 : -1}
                onClick={() => {
                  if (!unavailable) use(item, passage);
                }}
                onFocus={() => setActive(index)}
              >
                {action}
                {hint && <kbd id={`score-key-${key}`}>{hint}</kbd>}
              </button>
            );
          })}
        </div>
      )}
      {insert && (
        <InsertBarsDialog
          from={insert.target.from}
          to={insert.target.to}
          score={insert.source.page.score}
          onCancel={() => setInsert(null)}
          onApply={(placement, options) => applyInsert(insert, placement, options)}
        />
      )}
    </>
  );
}
