import {
  type KeyboardEventHandler,
  type MouseEvent,
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useState,
} from "react";
import { isMac } from "../editor/keys.ts";
import { Icon } from "./Icons.tsx";

export const command = isMac ? "⌘" : "Ctrl+";
export const option = isMac ? "⌥" : "Alt+";

interface ToolProps {
  readonly label: string;
  readonly hint?: string;
  readonly pressed?: boolean;
  readonly disabled?: boolean;
  readonly disabledReason?: string;
  readonly id?: string;
  readonly className?: string;
  readonly onKeyDown?: KeyboardEventHandler<HTMLButtonElement>;
  readonly onUse: (event?: MouseEvent<HTMLButtonElement>) => void;
  readonly children: ReactNode;
}

/** Pointer actions keep the current focus. Keyboard actions retain native button focus. */
export function Tool({
  label,
  hint,
  pressed,
  disabled,
  disabledReason,
  id,
  className,
  onKeyDown,
  onUse,
  children,
}: ToolProps) {
  const reason = disabled ? disabledReason : undefined;
  const title = hint ? `${label} (${hint})` : label;
  return (
    <button
      type="button"
      id={id}
      className={className}
      aria-label={label}
      aria-pressed={pressed}
      aria-description={reason}
      title={reason ? `${label} · ${reason}` : title}
      disabled={disabled}
      onKeyDown={onKeyDown}
      onPointerDown={(event) => event.preventDefault()}
      onClick={onUse}
    >
      {children}
    </button>
  );
}

const PALETTE_KEY = "F2";
const GLOBAL_KEY = "F8";
export const INSPECTOR_KEYS = { Song: "F5", Track: "F6" } as const;
export type InspectorPage = keyof typeof INSPECTOR_KEYS;

const PANES = [
  { id: "palette", label: "Editing palette", region: ".editing-palette", hint: PALETTE_KEY },
  { id: "global", label: "Global view", region: ".global-view", hint: GLOBAL_KEY },
  {
    id: "inspector",
    label: "Inspector",
    region: ".inspector",
    hint: `Song ${INSPECTOR_KEYS.Song} · Track ${INSPECTOR_KEYS.Track}`,
  },
] as const;

type Pane = (typeof PANES)[number]["id"];
type SidePane = Exclude<Pane, "global">;
type Room = "wide" | "medium" | "narrow";
type Preferences = Partial<Record<Pane, boolean>>;

type PaneShortcut =
  { readonly pane: Exclude<Pane, "inspector"> } | { readonly pane: "inspector"; readonly page: InspectorPage };

export function paneShortcut(event: KeyboardEvent): PaneShortcut | undefined {
  if (event.defaultPrevented || event.isComposing || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
    return;
  switch (event.key) {
    case PALETTE_KEY:
      return { pane: "palette" };
    case GLOBAL_KEY:
      return { pane: "global" };
    case INSPECTOR_KEYS.Song:
      return { pane: "inspector", page: "Song" };
    case INSPECTOR_KEYS.Track:
      return { pane: "inspector", page: "Track" };
  }
}

/** Side panes share the available width. A narrow window remembers one temporary side pane. */
export function paneLayout(room: Room, short: boolean, choices: Preferences, narrow: SidePane | null) {
  const global = choices.global ?? !short;
  if (room === "narrow")
    return { palette: narrow === "palette", inspector: narrow === "inspector", global, overlay: narrow };
  const palette = choices.palette ?? true;
  const inspector = choices.inspector ?? room === "wide";
  const overlay = room === "medium" && palette && inspector ? "inspector" : null;
  return { palette, inspector, global, overlay } as const;
}

function paneViewport() {
  const wide = globalThis.window?.matchMedia("(min-width: 1120px)");
  const medium = globalThis.window?.matchMedia("(min-width: 920px)");
  const tall = globalThis.window?.matchMedia("(min-height: 610px)");
  const read = () => {
    const room: Room = wide?.matches ? "wide" : medium?.matches ? "medium" : "narrow";
    return { room, short: !tall?.matches };
  };
  return { queries: [wide, medium, tall], read };
}

const toggleId = (pane: Pane) => `toggle-${pane}`;
const focusToggle = (pane: Pane) => document.getElementById(toggleId(pane))?.focus({ preventScroll: true });

/** Return focus while the disappearing pane still owns its focused control. */
export function focusBeforePaneRemoval(next: ReturnType<typeof paneLayout>) {
  const hidden = PANES.find(({ id, region }) => !next[id] && document.activeElement?.closest(region));
  if (hidden) focusToggle(hidden.id);
}

export function usePanes() {
  const viewport = useMemo(paneViewport, []);
  const [{ room, short }, setSize] = useState(viewport.read);
  const [choices, setChoices] = useState<Preferences>({});
  const [narrow, setNarrow] = useState<SidePane | null>(null);

  useLayoutEffect(() => {
    const resize = () => {
      const next = viewport.read();
      if (next.room !== room || next.short !== short) {
        focusBeforePaneRemoval(paneLayout(next.room, next.short, choices, narrow));
      }
      setSize((prior) => (prior.room === next.room && prior.short === next.short ? prior : next));
    };
    for (const media of viewport.queries) media?.addEventListener("change", resize);
    resize();
    return () => {
      for (const media of viewport.queries) media?.removeEventListener("change", resize);
    };
  }, [viewport, choices, narrow, room, short]);

  const layout = paneLayout(room, short, choices, narrow);

  const { overlay } = layout;
  const toggle = useCallback(
    (pane: Pane, visible: boolean) => {
      if (pane !== "global" && room === "narrow") setNarrow(visible ? null : pane);
      else setChoices((prior) => ({ ...prior, [pane]: !visible }));
      if (
        PANES.some(
          ({ id, region }) =>
            (id === pane || (room === "narrow" && pane !== "global" && id === overlay)) &&
            document.activeElement?.closest(region),
        )
      ) {
        focusToggle(pane);
      }
    },
    [overlay, room],
  );

  useEffect(() => {
    if (!overlay) return;
    const spec = PANES.find(({ id }) => id === overlay);
    if (!spec) return;
    const onEscape = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.key !== "Escape" || !(event.target instanceof Element)) return;
      if (event.target.id !== toggleId(overlay) && !event.target.closest(spec.region)) return;
      event.preventDefault();
      toggle(overlay, true);
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [overlay, toggle]);

  return { layout, toggle };
}

export function PaneToggles({ layout, toggle }: ReturnType<typeof usePanes>) {
  return (
    <fieldset className="tools pane-toggles" aria-label="Workspace panes">
      {PANES.map(({ id, label, hint }) => (
        <Tool
          key={id}
          id={toggleId(id)}
          label={label}
          hint={hint}
          pressed={layout[id]}
          onUse={() => toggle(id, layout[id])}
        >
          <Icon name={id} />
        </Tool>
      ))}
    </fieldset>
  );
}
