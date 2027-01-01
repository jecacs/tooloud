import { isTauri } from "@tauri-apps/api/core";
import { type ComponentProps, useCallback, useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import { App } from "../App.tsx";
import { BarDurationCheck } from "../editor/BarDurationCheck.tsx";
import { isMac } from "../editor/keys.ts";
import { ProjectDialog } from "../SongControls.tsx";
import type { SessionPort } from "../session/protocol.ts";
import type { DocumentDesk } from "./DocumentDesk.ts";
import { observeOverlayScrollbars } from "./overlay-scrollbars.ts";

export function DocumentWindow({
  desk,
  port,
  createRenderer,
}: {
  readonly desk: DocumentDesk;
  readonly port: SessionPort;
  readonly createRenderer?: ComponentProps<typeof App>["createRenderer"];
}) {
  const view = useSyncExternalStore(desk.subscribe, desk.state);
  const editor = view.active?.editor ?? desk.emptyEditor;
  const { prompt, checkingClose, closing, error } = view;
  const closingDocument = Boolean(prompt || checkingClose || closing);
  const closeOrigin = useRef<{ readonly element: HTMLElement | null; readonly activation: number } | null>(null);

  const lastFocus = useRef<{ element: HTMLElement | null; version: number }>({ element: null, version: 0 });

  useLayoutEffect(() => {
    if (isTauri() && /^Linux\b/.test(navigator.platform)) return observeOverlayScrollbars(document.documentElement);
  }, []);

  useLayoutEffect(() => {
    const remember = (event: FocusEvent) => {
      if (!(event.target instanceof HTMLElement) || event.target === document.body) return;
      lastFocus.current = { element: event.target, version: lastFocus.current.version + 1 };
    };
    document.addEventListener("focusin", remember);
    return () => document.removeEventListener("focusin", remember);
  }, []);

  const restoreFocusAfter = useCallback(
    (run: () => Promise<void>) => {
      const origin = document.activeElement;
      const init = lastFocus.current.version;
      const activation = desk.state().activation;
      void run().finally(() => {
        requestAnimationFrame(() => {
          if (
            origin instanceof HTMLElement &&
            origin.isConnected &&
            document.activeElement === document.body &&
            init === lastFocus.current.version &&
            activation === desk.state().activation
          )
            origin.focus({ preventScroll: true });
        });
      });
    },
    [desk],
  );

  useLayoutEffect(() => {
    const focused = document.activeElement;
    if (closingDocument) {
      closeOrigin.current ??= {
        element: focused instanceof HTMLElement && focused !== document.body ? focused : lastFocus.current.element,
        activation: view.activation,
      };
      return;
    }
    const origin = closeOrigin.current;
    closeOrigin.current = null;
    if (!origin || !view.active || (focused !== document.body && focused?.isConnected)) return;
    const target =
      origin.activation === view.activation && origin.element?.isConnected
        ? origin.element
        : document.querySelector<HTMLElement>(".sheet");
    target?.focus({ preventScroll: true });
  }, [closingDocument, view.activation, view.active]);

  useEffect(() => {
    void desk.start();
    const beforeUnload = (event: BeforeUnloadEvent) => {
      if (!desk.hasPendingWork() && !document.querySelector(".import-review")) return;
      event.preventDefault();
      event.returnValue = "";
    };
    const close = () => void desk.requestClose(null, true);
    const shortcuts = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.altKey) return;
      const key = event.key.toLowerCase();
      const primary = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      const cycle = key === "tab" && event.ctrlKey && !event.metaKey;
      const create = primary && key === "n" && !event.shiftKey;
      const close = primary && key === "w";
      if (!cycle && !create && !close) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.repeat) return;
      if (cycle) desk.cycle(event.shiftKey);
      else if (create) restoreFocusAfter(() => desk.open());
      else if (event.shiftKey) void desk.requestClose(null);
      else {
        const active = desk.state().active;
        if (active) void desk.requestClose(active.id);
      }
    };
    window.addEventListener("beforeunload", beforeUnload);
    window.addEventListener("tooloud-close-request", close);
    window.addEventListener("keydown", shortcuts, true);
    return () => {
      window.removeEventListener("beforeunload", beforeUnload);
      window.removeEventListener("tooloud-close-request", close);
      window.removeEventListener("keydown", shortcuts, true);
    };
  }, [desk, restoreFocusAfter]);

  return (
    <>
      <App editor={editor} documents={{ desk, view, restoreFocusAfter }} {...(createRenderer && { createRenderer })} />
      {view.active && <BarDurationCheck editor={editor} port={port} />}
      {prompt && (
        <ProjectDialog
          key={prompt.id}
          title={`Close ${prompt.title}?`}
          restoreFocus
          cancel={() => void desk.decideClose("cancel")}
          actions={
            prompt.uncertain ? (
              <button type="button" onClick={() => void desk.decideClose("leave")}>
                Leave for recovery
              </button>
            ) : (
              <>
                <button type="button" onClick={() => void desk.decideClose("save")}>
                  Save
                </button>
                <button type="button" onClick={() => void desk.decideClose("discard")}>
                  Discard and Close
                </button>
              </>
            )
          }
        >
          {prompt.uncertain
            ? "Release this project and preserve its work on disk for recovery."
            : "Save the current changes or discard them before closing the score."}
        </ProjectDialog>
      )}
      {checkingClose && (
        <ProjectDialog
          title="Check Close result"
          busy={closing}
          cancel={() => void desk.retryClose()}
          cancelLabel="Check Close result"
          cancelOnEscape={false}
          actions={null}
        >
          {error ?? "Checking the pending Close request…"}
        </ProjectDialog>
      )}
    </>
  );
}
