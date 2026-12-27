import { type KeyboardEvent, type RefObject, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { currentStop, type Editor, type EditorState } from "../editor/editor.ts";
import { isMac } from "../editor/keys.ts";
import type { BarCommand } from "../session/protocol.ts";
import { command } from "./Frame.tsx";
import "./bar-menu.css";

const EDIT = [
  { id: "cut", label: "Cut", hint: `${command}X` },
  { id: "copy", label: "Copy", hint: `${command}C` },
  { id: "paste", label: "Paste", hint: `${command}V` },
  { id: "pasteInsert", label: "Paste before", hint: isMac ? "⇧⌘V" : "Ctrl+Shift+V" },
  { id: "duplicate", label: "Duplicate", hint: `${command}D` },
  { id: "clear", label: "Clear contents", hint: "Delete" },
] as const;

const BAR = [
  { id: "insertBefore", label: "Insert bar before", hint: isMac ? "" : "Insert" },
  { id: "insertAfter", label: "Insert bar after", hint: "" },
  { id: "delete", label: "Delete bars", hint: isMac ? "⌃−" : "Ctrl+Delete" },
] as const;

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

/** A menu binds its choices to the same score and selection until dismissed. */
export function BarMenus({
  editor,
  state,
  context,
  clearContext,
  drawingGate,
  editingBlocked = false,
}: {
  readonly editor: Editor;
  readonly state: EditorState | null;
  readonly context: MeasureContext | null;
  readonly clearContext: () => void;
  readonly drawingGate: RefObject<BarDrawingGate | null>;
  readonly editingBlocked?: boolean;
}) {
  const [toolbar, setToolbar] = useState<{ source: EditorState; menu: Menu; bottom: boolean } | null>(null);
  const [active, setActive] = useState(0);
  const popup = useRef<HTMLDivElement>(null);
  const titles = useRef(new Map<Title, HTMLButtonElement>());
  const opened = context
    ? { source: context.state, menu: { kind: "Measure", from: context.from, x: context.x, y: context.y } as const }
    : toolbar;
  const source = opened?.source;
  const beatBlocked = useSyncExternalStore(editor.subscribeBeatAvailability, editor.beatCommandsBlocked);
  const canUse = !beatBlocked && (context?.drawingGate ? context.drawingGate(state) : !editingBlocked);
  const menu =
    canUse && opened && sameBarTarget(opened.source, state) && !chooserOpen(editor, state) ? opened.menu : null;
  const items = menu?.kind === "Edit" ? EDIT : menu?.kind === "Bar" ? BAR : [...EDIT, ...BAR];
  const itemCount = items.length;
  const bottom = !context && Boolean(toolbar?.bottom);

  function close(restore: boolean) {
    clearContext();
    setToolbar(null);
    if (restore) menu?.from.focus({ preventScroll: true });
  }

  function openTitle(kind: Title, from: HTMLButtonElement, bottom = false) {
    const source = editor.state();
    if (!source || editor.beatCommandsBlocked() || chooserOpen(editor, source)) return;
    if (!drawingGate.current?.(source)) {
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

  function use(command: BarCommand) {
    const live = editor.state();
    const gate = context?.drawingGate ?? drawingGate.current;
    const current =
      source &&
      !editor.beatCommandsBlocked() &&
      sameBarTarget(source, live) &&
      !chooserOpen(editor, live) &&
      gate?.(live);
    close(true);
    if (current) {
      editor.setFollowing(false);
      void editor.bars(command);
    }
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
            disabled={!state || editingBlocked || beatBlocked}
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
          {items.map(({ id, label, hint }, index) => {
            const unavailable = (id === "paste" || id === "pasteInsert") && !state?.page.clipboard;
            const action = state && state.page.score.parts.length > 1 ? `${label} on all tracks` : label;
            return (
              <button
                key={id}
                type="button"
                role="menuitem"
                aria-label={action}
                aria-describedby={hint ? `score-key-${id}` : undefined}
                aria-disabled={unavailable || undefined}
                tabIndex={active === index ? 0 : -1}
                onClick={() => {
                  if (!unavailable) use(id);
                }}
                onFocus={() => setActive(index)}
              >
                {action}
                {hint && <kbd id={`score-key-${id}`}>{hint}</kbd>}
              </button>
            );
          })}
        </div>
      )}
    </>
  );
}
