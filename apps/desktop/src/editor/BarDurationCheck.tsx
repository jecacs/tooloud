import { useEffect, useId, useRef, useState } from "react";
import { flushSync } from "react-dom";
import type { SessionPort } from "../session/protocol.ts";
import { chooserOpen } from "../workspace/BarMenus.tsx";
import { trackName } from "../workspace/overview.ts";
import { type BarDuration, checkBarDuration } from "./bar-duration.ts";
import type { Editor, EditorState } from "./editor.ts";
import "./bar-duration.css";

const WAIT_MS = 5000;
const MAX_UNSETTLED = 2;
const CHECKING = "Checking bars…";
const TIMED_OUT = "The score could not be checked in time.";
const scoreSurface = '.sheet[role="application"][aria-label="Score"]';
const otherPopup = 'dialog[open]:not(.bar-duration-check), [role="menu"]';

function describe(result: BarDuration, source: EditorState): string {
  if (result.kind === "full") return "All bars are full.";
  const { bar, track, staff, voice } = result;
  const part = source.page.score.parts[track - 1];
  const name = part ? ` (${trackName(part.instrument, source, track - 1)})` : "";
  const staffLabel = part && part.staves.length > 1 ? `, staff ${staff}` : "";
  return `Bar ${bar}, track ${track}${name}${staffLabel}, voice ${voice} is incomplete.`;
}

/** An inspection of the open score. It never joins the editor's command queue. */
export function BarDurationCheck({
  editor,
  port,
}: {
  readonly editor: Editor;
  readonly port: Pick<SessionPort, "read">;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useId();
  const description = useId();
  const [message, setMessage] = useState(CHECKING);

  useEffect(() => {
    const modal = dialog.current;
    if (!modal) return;
    interface Check {
      readonly source: EditorState;
      readonly sheet: HTMLElement;
      readonly controller: AbortController;
      readonly timeout: number | undefined;
      readonly deadline: number;
    }
    let active: Check | null = null;
    // The port cannot cancel an outstanding read. Reserve one slot for a retry
    // while a retired read drains, and bound the number of outstanding replies.
    let unsettled = 0;

    const ready = (source: EditorState) =>
      editor.state() === source &&
      editor.barDurationAvailable() &&
      !chooserOpen(editor, source) &&
      !document.querySelector(otherPopup);

    const current = (check: Check) => active === check && modal.open && check.sheet.isConnected && ready(check.source);

    const retire = (restoreFocus: boolean) => {
      const check = active;
      if (!check) return;
      active = null;
      check.controller.abort();
      clearTimeout(check.timeout);
      if (modal.open) modal.close();
      if (
        restoreFocus &&
        editor.state() === check.source &&
        check.sheet.isConnected &&
        document.activeElement === document.body &&
        !document.querySelector(otherPopup)
      ) {
        check.sheet.focus({ preventScroll: true });
      }
    };

    function publish(check: Check, text: string) {
      if (current(check)) {
        if (!check.controller.signal.aborted) {
          setMessage(performance.now() >= check.deadline ? TIMED_OUT : text);
        }
      } else if (active === check) {
        retire(false);
      }
    }

    async function read(check: Check) {
      try {
        const result = await checkBarDuration(port, check.source.page, check.controller.signal);
        publish(check, describe(result, check.source));
      } catch {
        publish(check, "The score could not be checked.");
      } finally {
        clearTimeout(check.timeout);
        unsettled -= 1;
      }
    }

    const press = (event: KeyboardEvent) => {
      if (
        event.key !== "F4" ||
        event.defaultPrevented ||
        event.repeat ||
        event.isComposing ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        event.shiftKey
      ) {
        return;
      }
      const sheet = event.target;
      const source = editor.state();
      if (
        active ||
        !source ||
        !(sheet instanceof HTMLElement) ||
        sheet !== document.activeElement ||
        !sheet.isConnected ||
        !sheet.matches(scoreSurface) ||
        !ready(source)
      ) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const controller = new AbortController();
      const deadline = performance.now() + WAIT_MS;
      const canRead = unsettled < MAX_UNSETTLED;
      const timeout = canRead
        ? window.setTimeout(() => {
            publish(check, TIMED_OUT);
            controller.abort();
          }, WAIT_MS)
        : undefined;
      const check = { source, sheet, controller, timeout, deadline };
      active = check;
      // Install the new text before the browser moves focus into the dialog.
      flushSync(() =>
        setMessage(canRead ? CHECKING : "Previous score reads are still pending. Try again when they finish."),
      );
      modal.showModal();
      if (!canRead) return;
      unsettled += 1;
      void read(check);
    };

    const unsubscribe = editor.subscribeTextEditAvailability(() => {
      if (active && !current(active)) retire(false);
    });
    const closed = () => {
      if (!modal.open) retire(true);
    };
    const dismiss = (event: Event) => {
      event.preventDefault();
      retire(true);
    };
    modal.addEventListener("cancel", dismiss);
    modal.addEventListener("submit", dismiss);
    modal.addEventListener("close", closed);
    document.addEventListener("keydown", press, true);
    return () => {
      document.removeEventListener("keydown", press, true);
      modal.removeEventListener("cancel", dismiss);
      modal.removeEventListener("submit", dismiss);
      modal.removeEventListener("close", closed);
      unsubscribe();
      retire(false);
    };
  }, [editor, port]);

  return (
    <dialog
      ref={dialog}
      className="bar-duration-check"
      aria-labelledby={heading}
      aria-describedby={description}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.repeat && (event.key === "Enter" || event.key === " ")) event.preventDefault();
      }}
    >
      <span className="bar-duration-info" aria-hidden="true">
        i
      </span>
      <h2 id={heading}>Check Bar Duration</h2>
      <p id={description} role="status">
        {message}
      </p>
      <form method="dialog">
        <button type="submit">OK</button>
      </form>
    </dialog>
  );
}
