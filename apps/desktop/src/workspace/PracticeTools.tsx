import { useCallback, useId, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { Editor } from "../editor/editor.ts";
import { Tool } from "./Frame.tsx";
import { Icon } from "./Icons.tsx";

const compactDisplay = "(max-width: 880px)";

function playButton(root: HTMLElement | null): HTMLButtonElement | null {
  return root?.closest(".transport")?.querySelector<HTMLButtonElement>(".preview-navigation button.play") ?? null;
}

function canMoveFocus(root: HTMLElement): boolean {
  return root.isConnected && document.hasFocus() && !document.querySelector('dialog[open], [aria-modal="true"]');
}

interface PracticeToolsProps {
  readonly editor: Editor;
  readonly countIn: boolean;
  readonly metronome: boolean;
  readonly disabled: boolean;
}

export function PracticeTools({ editor, countIn, metronome, disabled }: PracticeToolsProps) {
  const [compact, setCompact] = useState(() => window.matchMedia(compactDisplay).matches);
  const [disclosed, setDisclosed] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);
  const id = useId();
  const open = compact && disclosed && !disabled;
  const settings = `Count-in ${countIn ? "on" : "off"}. Metronome ${metronome ? "on" : "off"}.`;

  // Starting playback retires the disclosure before Stop can re-enable it.
  if (disclosed && disabled) setDisclosed(false);

  useLayoutEffect(() => {
    const media = window.matchMedia(compactDisplay);
    function change({ matches }: MediaQueryListEvent) {
      const group = root.current;
      const previous = document.activeElement;
      const owned = previous instanceof HTMLButtonElement && group?.contains(previous);
      const label = previous?.getAttribute("aria-label") === "Metronome" ? "Metronome" : "Count-in";

      // Commit the new controls while this media event still owns the focus handoff.
      flushSync(() => {
        setCompact(matches);
        setDisclosed(false);
      });

      if (!owned || !group || !canMoveFocus(group)) return;
      const current = document.activeElement;
      if (current !== previous && (current !== document.body || previous.isConnected)) return;
      const replacement = matches ? trigger.current : group.querySelector<HTMLButtonElement>(`[aria-label="${label}"]`);
      if (replacement && !replacement.disabled) replacement.focus({ preventScroll: true });
    }
    media.addEventListener("change", change);
    setCompact(media.matches);
    return () => media.removeEventListener("change", change);
  }, []);

  useLayoutEffect(() => {
    const group = root.current;
    const play = playButton(group);
    const transport = play?.closest<HTMLElement>(".transport");
    if (!group || !play || !transport) return;
    let pointer: { readonly event: MouseEvent; readonly previous: Element } | null = null;
    const remember = (event: MouseEvent) => {
      const previous = document.activeElement;
      const { phase } = editor.playback();
      pointer =
        event.button === 0 &&
        event.detail > 0 &&
        phase !== "starting" &&
        phase !== "playing" &&
        previous &&
        group.contains(previous) &&
        event.composedPath().includes(play)
          ? { event, previous }
          : null;
    };
    const unsubscribe = editor.subscribePlayback(() => {
      if (editor.playback().phase !== "starting") return;
      const owner = pointer;
      pointer = null;
      // The starting update is synchronous with the pointer click. Later starts and failures have no claim.
      if (
        owner &&
        owner.event.eventPhase !== Event.NONE &&
        document.activeElement === owner.previous &&
        group.contains(owner.previous) &&
        canMoveFocus(group) &&
        play === playButton(group)
      )
        play.focus({ preventScroll: true });
    });
    transport.addEventListener("click", remember, true);
    return () => {
      unsubscribe();
      transport.removeEventListener("click", remember, true);
    };
  }, [editor]);

  const close = useCallback((restoreFocus: boolean) => {
    setDisclosed(false);
    if (restoreFocus && popup.current?.contains(document.activeElement)) {
      trigger.current?.focus({ preventScroll: true });
    }
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    if (document.activeElement === trigger.current) {
      popup.current?.querySelector("button")?.focus({ preventScroll: true });
    }
    function dismissOutside(event: PointerEvent) {
      if (!(event.target instanceof Node) || root.current?.contains(event.target)) return;
      // The transport can refuse before starting. Its Play action decides whether this focus moves.
      const play = playButton(root.current);
      if (play && event.composedPath().includes(play)) return;
      close(true);
    }
    function dismissOnFocus(event: FocusEvent) {
      if (event.target instanceof Node && !root.current?.contains(event.target)) close(false);
    }
    function dismissOnEscape(event: KeyboardEvent) {
      if (
        event.key !== "Escape" ||
        event.isComposing ||
        !(event.target instanceof Node) ||
        !root.current?.contains(event.target)
      )
        return;
      event.preventDefault();
      event.stopPropagation();
      close(true);
    }
    document.addEventListener("pointerdown", dismissOutside, true);
    document.addEventListener("focusin", dismissOnFocus);
    document.addEventListener("keydown", dismissOnEscape, true);
    return () => {
      document.removeEventListener("pointerdown", dismissOutside, true);
      document.removeEventListener("focusin", dismissOnFocus);
      document.removeEventListener("keydown", dismissOnEscape, true);
    };
  }, [open, close]);

  const controls = (
    <>
      <Tool
        label="Count-in"
        hint="Count one bar before playing"
        pressed={countIn}
        disabled={disabled}
        onUse={() => editor.togglePracticeClick("countIn")}
      >
        <Icon name="countIn" />
        {compact && "Count-in"}
      </Tool>
      <Tool
        label="Metronome"
        hint="Click on each beat during playback"
        pressed={metronome}
        disabled={disabled}
        onUse={() => editor.togglePracticeClick("metronome")}
      >
        <Icon name="metronome" />
        {compact && "Metronome"}
      </Tool>
    </>
  );

  return (
    <div className="practice-tools" ref={root}>
      {compact ? (
        <button
          type="button"
          ref={trigger}
          className="practice-disclosure"
          aria-label="Practice tools"
          aria-description={settings}
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          data-engaged={countIn || metronome || undefined}
          title={`Practice tools · ${settings}`}
          disabled={disabled}
          onClick={(event) => {
            if (open) close(true);
            else {
              event.currentTarget.focus({ preventScroll: true });
              setDisclosed(true);
            }
          }}
        >
          <Icon name="metronome" />
        </button>
      ) : (
        controls
      )}
      {open && (
        // biome-ignore lint/a11y/useSemanticElements: Non-form disclosure with native toggle buttons.
        <div id={id} ref={popup} className="practice-popup" role="group" aria-label="Practice tools">
          {controls}
        </div>
      )}
    </div>
  );
}
