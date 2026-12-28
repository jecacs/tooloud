import {
  type KeyboardEvent,
  type MutableRefObject,
  type PointerEvent,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { tabDestination, tabMoveBefore, tabScrollOffset } from "./document-tab-order.ts";
import "./document-tabs.css";

interface DocumentTab {
  readonly id: string;
  readonly title: string;
  readonly dirty: boolean;
}

interface DocumentTabsProps {
  readonly items: readonly DocumentTab[];
  readonly active: string;
  readonly disabled: boolean;
  readonly restoreDrag?: MutableRefObject<(() => boolean) | null>;
  readonly onSelect: (id: string) => void;
  readonly onNew: () => void;
  readonly onClose: (id: string) => void;
  readonly onCloseAll: () => void;
  readonly onSave: (id: string) => void;
  readonly onMove: (id: string, before: string | null) => void;
}

interface TabMenu {
  readonly id: string;
  readonly tab: HTMLButtonElement;
  readonly origin: HTMLElement | null;
  readonly x: number;
  readonly scrollLeft: number;
}

interface TabDrag {
  readonly tab: HTMLButtonElement;
  readonly id: string;
  readonly pointer: number;
  readonly startX: number;
  readonly startY: number;
  x: number;
  y: number;
  moved: boolean;
}

interface DropPreview {
  readonly id: string;
  readonly before: string | null | undefined;
}

const menuActions = ["Save", "Close", "Close all"] as const;
const tabButtons = (list: HTMLDivElement) => [...list.querySelectorAll<HTMLButtonElement>(".document-tab")];

function restoreMenuFocus(menu: TabMenu) {
  const origin = menu.origin?.isConnected ? menu.origin : menu.tab;
  if (origin.isConnected) origin.focus({ preventScroll: true });
}

export function DocumentTabs({
  items,
  active,
  disabled,
  restoreDrag,
  onSelect,
  onNew,
  onClose,
  onCloseAll,
  onSave,
  onMove,
}: DocumentTabsProps) {
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const newScore = useRef<HTMLButtonElement>(null);
  const menuRoot = useRef<HTMLDivElement>(null);
  const drag = useRef<TabDrag | null>(null);
  const dragFrame = useRef(0);
  const suppressClick = useRef(false);
  const [edges, setEdges] = useState({ overflow: false, earlier: false, later: false });
  const [menu, setMenu] = useState<TabMenu | null>(null);
  const [preview, setPreview] = useState<DropPreview | null>(null);
  const order = JSON.stringify(items.map(({ id }) => id));

  useLayoutEffect(() => {
    if (!restoreDrag) return;
    restoreDrag.current = () => drag.current !== null;
    return () => {
      restoreDrag.current = null;
    };
  }, [restoreDrag]);

  const measure = useCallback(() => {
    const strip = root.current;
    const viewport = list.current;
    const plus = newScore.current;
    if (!strip || !viewport || !plus) return;
    const { scrollLeft, scrollWidth, clientWidth } = viewport;
    // Use the space before adding the arrows, so they disappear once every tab fits.
    const overflow = scrollWidth > strip.clientWidth - plus.offsetWidth;
    const earlier = scrollLeft > 0;
    const later = scrollWidth - clientWidth - scrollLeft > 1;
    setEdges((previous) =>
      previous.overflow === overflow && previous.earlier === earlier && previous.later === later
        ? previous
        : { overflow, earlier, later },
    );
  }, []);

  const reveal = useCallback(() => {
    const viewport = list.current;
    if (!viewport) return;
    const currentTab = tabButtons(viewport).find((tab) => tab.dataset.document === active);
    if (!currentTab) return;
    const tab = currentTab.getBoundingClientRect();
    const view = viewport.getBoundingClientRect();
    if (tab.left < view.left) viewport.scrollLeft += tab.left - view.left;
    else if (tab.right > view.right) viewport.scrollLeft += tab.right - view.right;
  }, [active]);

  useLayoutEffect(() => {
    const strip = root.current;
    if (!strip) return;
    const observer = new ResizeObserver(() => {
      reveal();
      measure();
    });
    observer.observe(strip);
    return () => observer.disconnect();
  }, [measure, reveal]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: tab order and arrow visibility change the selected tab's position
  useLayoutEffect(() => {
    reveal();
    measure();
  }, [reveal, measure, order, edges.overflow]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: retire interactions whenever their documents or availability change
  useLayoutEffect(() => {
    setMenu(null);
    setPreview(null);
    return () => {
      const current = drag.current;
      drag.current = null;
      cancelAnimationFrame(dragFrame.current);
      dragFrame.current = 0;
      if (current) {
        suppressClick.current = true;
        if (current.tab.hasPointerCapture(current.pointer)) current.tab.releasePointerCapture(current.pointer);
      }
    };
  }, [active, order, disabled]);

  useLayoutEffect(() => {
    const popup = menuRoot.current;
    if (!menu || !popup) return;
    const { bottom } = menu.tab.getBoundingClientRect();
    popup.style.left = `${Math.max(4, Math.min(menu.x, window.innerWidth - popup.offsetWidth - 4))}px`;
    const top = bottom + popup.offsetHeight <= window.innerHeight - 4 ? bottom : bottom - popup.offsetHeight;
    popup.style.top = `${Math.max(4, top)}px`;
    popup.querySelector("button")?.focus({ preventScroll: true });

    function outside(event: Event) {
      if (!(event.target instanceof Node) || popup?.contains(event.target)) return;
      if (event.type === "pointerdown" && popup?.contains(document.activeElement) && menu) restoreMenuFocus(menu);
      setMenu(null);
    }

    function dismiss() {
      if (menu) restoreMenuFocus(menu);
      setMenu(null);
    }

    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("focusin", outside);
    window.addEventListener("resize", dismiss);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("focusin", outside);
      window.removeEventListener("resize", dismiss);
    };
  }, [menu]);

  function scrollTabs(direction: -1 | 1) {
    const viewport = list.current;
    if (!viewport || disabled) return;
    viewport.scrollLeft = tabScrollOffset(viewport.scrollLeft, viewport.clientWidth, viewport.scrollWidth, direction);
  }

  function openMenu(tab: HTMLButtonElement, id: string, x: number) {
    const viewport = list.current;
    if (!viewport || disabled || drag.current || !items.some((item) => item.id === id)) return;
    const focused = document.activeElement;
    const origin = menu?.origin ?? (focused instanceof HTMLElement && focused !== document.body ? focused : null);
    setMenu({ id, tab, origin, x, scrollLeft: viewport.scrollLeft });
  }

  function closeMenu(restore = true) {
    if (restore && menu) restoreMenuFocus(menu);
    setMenu(null);
  }

  function listScrolled() {
    measure();
    // A queued notification for the already visible position leaves the new menu anchored.
    if (menu && menu.scrollLeft !== list.current?.scrollLeft) {
      closeMenu(menuRoot.current?.contains(document.activeElement) ?? false);
    }
  }

  function act(action: (typeof menuActions)[number]) {
    if (!menu || disabled || !items.some((item) => item.id === menu.id)) return;
    // Scrolling can move the anchor before the browser delivers its scroll event.
    const anchored = menu.scrollLeft === list.current?.scrollLeft;
    closeMenu();
    if (!anchored) return;
    if (action === "Close all") onCloseAll();
    else if (action === "Save") onSave(menu.id);
    else onClose(menu.id);
  }

  function tabKey(event: KeyboardEvent<HTMLButtonElement>, id: string) {
    if (disabled || event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    const tab = event.currentTarget;
    if ((event.key === "F10" && event.shiftKey) || event.key === "ContextMenu") {
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) openMenu(tab, id, tab.getBoundingClientRect().left);
      return;
    }
    const target = tabDestination(items, id, event.key);
    if (target === undefined) {
      if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    if (target !== id && list.current) {
      tabButtons(list.current)
        .find((button) => button.dataset.document === target)
        ?.focus({ preventScroll: true });
      onSelect(target);
    }
  }

  function menuKey(event: KeyboardEvent<HTMLDivElement>) {
    if (event.nativeEvent.isComposing || event.altKey || event.ctrlKey || event.metaKey) return;
    const buttons = [...event.currentTarget.querySelectorAll("button")];
    const current = buttons.findIndex((button) => button.matches(":focus"));
    let next: number;
    switch (event.key) {
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        closeMenu();
        return;
      case "Tab":
        closeMenu();
        return;
      case "ArrowUp":
        next = (current + buttons.length - 1) % buttons.length;
        break;
      case "ArrowDown":
        next = (current + 1) % buttons.length;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = buttons.length - 1;
        break;
      default:
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    buttons[next]?.focus({ preventScroll: true });
  }

  function startDrag(event: PointerEvent<HTMLButtonElement>, id: string) {
    if (!event.isPrimary || disabled) return;
    // Keep the score ready for typing after a mouse selection or a reorder.
    event.preventDefault();
    if (event.button !== 0 || drag.current) return;
    const tab = event.currentTarget;
    drag.current = {
      tab,
      id,
      pointer: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      x: event.clientX,
      y: event.clientY,
      moved: false,
    };
    tab.setPointerCapture(event.pointerId);
  }

  function inDropArea(current: TabDrag, viewport: HTMLDivElement) {
    const band = root.current?.getBoundingClientRect();
    const view = viewport.getBoundingClientRect();
    return (
      band && current.x >= band.left && current.x <= band.right && current.y >= view.top && current.y <= view.bottom
    );
  }

  function dropBefore(current: TabDrag, viewport: HTMLDivElement) {
    if (!inDropArea(current, viewport)) return undefined;
    const next = tabButtons(viewport).find((tab) => {
      if (tab === current.tab) return false;
      const { left, width } = tab.getBoundingClientRect();
      return current.x < left + width / 2;
    });
    return tabMoveBefore(items, current.id, next?.dataset.document ?? null);
  }

  function previewDrag() {
    dragFrame.current = 0;
    const current = drag.current;
    const viewport = list.current;
    if (!current?.moved || !viewport) return;
    if (inDropArea(current, viewport)) {
      const view = viewport.getBoundingClientRect();
      const edge = Math.min(20, view.width / 4);
      const previous = viewport.scrollLeft;
      if (current.x < view.left + edge) viewport.scrollLeft -= 8;
      else if (current.x > view.right - edge) viewport.scrollLeft += 8;
      if (viewport.scrollLeft !== previous) dragFrame.current = requestAnimationFrame(previewDrag);
    }
    const before = dropBefore(current, viewport);
    setPreview((prior) => (prior?.id === current.id && prior.before === before ? prior : { id: current.id, before }));
  }

  function moveDrag(event: PointerEvent<HTMLDivElement>) {
    const current = drag.current;
    if (!current || current.pointer !== event.pointerId) return;
    current.x = event.clientX;
    current.y = event.clientY;
    current.moved ||= Math.hypot(current.x - current.startX, current.y - current.startY) >= 5;
    if (current.moved && !dragFrame.current) previewDrag();
  }

  function endDrag(event: PointerEvent<HTMLDivElement>) {
    const current = drag.current;
    const viewport = list.current;
    if (!current || current.pointer !== event.pointerId || event.target !== current.tab) return;
    drag.current = null;
    cancelAnimationFrame(dragFrame.current);
    dragFrame.current = 0;
    setPreview(null);
    current.x = event.clientX;
    current.y = event.clientY;
    suppressClick.current =
      current.moved ||
      event.type !== "pointerup" ||
      !current.tab.contains(document.elementFromPoint(current.x, current.y));
    if (disabled || !viewport || !current.moved || event.type !== "pointerup") return;
    const before = dropBefore(current, viewport);
    if (before !== undefined) onMove(current.id, before);
  }

  function scrollButton(direction: -1 | 1, title: string, available: boolean) {
    return (
      <button
        type="button"
        className="document-tab-control"
        tabIndex={-1}
        aria-label={title}
        title={title}
        disabled={disabled || !available}
        onPointerDown={(event) => event.preventDefault()}
        onClick={() => scrollTabs(direction)}
      >
        <TabIcon name={direction < 0 ? "earlier" : "later"} />
      </button>
    );
  }

  return (
    <div
      className="document-tabs"
      dir="ltr"
      ref={root}
      onPointerDownCapture={(event) => {
        if (event.isPrimary && event.button === 0 && !drag.current) suppressClick.current = false;
      }}
      onPointerMove={moveDrag}
      onPointerUp={endDrag}
      onPointerCancel={endDrag}
      onLostPointerCapture={endDrag}
      onClickCapture={(event) => {
        if (event.detail === 0 || !suppressClick.current) return;
        event.preventDefault();
        event.stopPropagation();
      }}
    >
      {edges.overflow && scrollButton(-1, "Earlier tabs", edges.earlier)}
      <div className="document-tab-list" role="tablist" aria-label="Open scores" ref={list} onScroll={listScrolled}>
        {items.map(({ id, title, dirty }) => (
          <div
            className="document-tab-slot"
            role="presentation"
            key={id}
            data-dragging={preview?.id === id || undefined}
            data-drop-before={preview?.before === id || undefined}
            data-drop-after={(preview?.before === null && items.at(-1)?.id === id) || undefined}
          >
            <button
              className="document-tab"
              type="button"
              role="tab"
              aria-selected={id === active}
              aria-current={id === active ? "page" : undefined}
              aria-description={dirty ? "Unsaved changes" : undefined}
              aria-haspopup="menu"
              aria-expanded={menu?.id === id}
              data-document={id}
              data-dirty={dirty || undefined}
              disabled={disabled}
              tabIndex={id === active ? 0 : -1}
              title={title}
              onPointerDown={(event) => startDrag(event, id)}
              onClick={() => {
                if (!disabled) onSelect(id);
              }}
              onKeyDown={(event) => tabKey(event, id)}
              onContextMenu={(event) => {
                event.preventDefault();
                openMenu(event.currentTarget, id, event.clientX);
              }}
            >
              <span dir="auto">{title}</span>
            </button>
            <div className="document-tab-actions">
              <button
                type="button"
                aria-label={`Save ${title}`}
                title={`Save ${title}`}
                disabled={disabled}
                tabIndex={-1}
                onPointerDown={(event) => event.preventDefault()}
                onClick={() => {
                  if (!disabled) onSave(id);
                }}
              >
                <TabIcon name="save" />
              </button>
              <button
                type="button"
                aria-label={`Close ${title}`}
                title={`Close ${title}`}
                disabled={disabled}
                tabIndex={-1}
                onPointerDown={(event) => event.preventDefault()}
                onClick={() => {
                  if (!disabled) onClose(id);
                }}
              >
                <TabIcon name="close" />
              </button>
            </div>
          </div>
        ))}
      </div>
      {edges.overflow && scrollButton(1, "Later tabs", edges.later)}
      <button
        type="button"
        className="document-tab-control"
        aria-label="New score"
        title="New score"
        ref={newScore}
        disabled={disabled}
        onPointerDown={(event) => event.preventDefault()}
        onClick={() => {
          if (!disabled) onNew();
        }}
      >
        <TabIcon name="new" />
      </button>
      {menu && (
        <div
          className="document-tab-menu"
          role="menu"
          aria-label="Score tab actions"
          ref={menuRoot}
          onKeyDown={menuKey}
        >
          {menuActions.map((action) => (
            <button key={action} type="button" role="menuitem" tabIndex={-1} onClick={() => act(action)}>
              {action}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

const tabIconPaths = {
  new: "M6 2v8M2 6h8",
  save: "M2 1.5h6.8l1.7 1.7v7.3h-9v-9Zm2 0v3h4v-3m-4.5 9V7h5v3.5",
  close: "m3 3 6 6M9 3 3 9",
  earlier: "M7.5 2.5 4 6l3.5 3.5",
  later: "M4.5 2.5 8 6 4.5 9.5",
};

function TabIcon({ name }: { readonly name: keyof typeof tabIconPaths }) {
  return (
    <svg aria-hidden="true" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.25">
      <path d={tabIconPaths[name]} strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
