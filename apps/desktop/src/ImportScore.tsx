import { type MutableRefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Editor, ImportReplyLost } from "./editor/editor.ts";
import { reviewScore, uploadScore } from "./session/import.ts";
import type { ImportLocation, ImportReport, ImportSelection, ImportUpload } from "./session/protocol.ts";

interface Job {
  readonly selection: ImportSelection;
  readonly controller: AbortController;
  token?: string;
  deciding?: boolean;
}

type View =
  | { readonly state: "reading" | "parsing" }
  | { readonly state: "review" | "accepting" | "uncertain"; readonly report: ImportReport }
  | { readonly state: "failed"; readonly message: string };

interface Props {
  readonly editor: Editor;
  readonly port: ImportUpload;
  readonly ready: boolean;
  readonly session: string | undefined;
  readonly revision: string | undefined;
  readonly managed: boolean;
  readonly tabbed?: boolean | undefined;
  readonly cancelForNativeClose?: MutableRefObject<(() => boolean) | null> | undefined;
  readonly restoreBlocked?: MutableRefObject<(() => boolean) | null>;
  readonly focusScore: () => void;
  readonly onPanelChange: (open: boolean) => void;
}

function retire(job: Job, port: ImportUpload): void {
  job.controller.abort();
  void port.cancel(job.token ? { token: job.token } : job.selection).catch(() => {});
}

const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

export function ImportScore({
  editor,
  port,
  ready,
  session,
  revision,
  managed,
  tabbed,
  cancelForNativeClose,
  restoreBlocked,
  focusScore,
  onPanelChange,
}: Props) {
  const [view, setView] = useState<View | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const picker = useRef(false);
  const decline = useRef<HTMLButtonElement>(null);
  const active = useRef<Job | null>(null);
  const panel = useCallback((section: HTMLElement | null) => onPanelChange(section !== null), [onPanelChange]);
  const phase = view?.state;
  const deciding = phase === "accepting" || phase === "uncertain";
  const review = view && "report" in view ? view.report : null;

  useLayoutEffect(() => {
    if (!restoreBlocked) return;
    const file = input.current;
    const cancelled = () => {
      picker.current = false;
    };
    file?.addEventListener("cancel", cancelled);
    restoreBlocked.current = () => picker.current || active.current !== null;
    return () => {
      file?.removeEventListener("cancel", cancelled);
      restoreBlocked.current = null;
    };
  }, [restoreBlocked]);

  useEffect(() => {
    const job = active.current;
    if (!job || job.deciding || (job.selection.session === session && job.selection.revision === revision)) return;
    active.current = null;
    retire(job, port);
    setNotice(null);
    setView({ state: "failed", message: "The open score changed. Choose the file again to review it." });
  }, [session, revision, port]);

  useEffect(
    () => () => {
      const job = active.current;
      active.current = null;
      if (job && !job.deciding) retire(job, port);
    },
    [port],
  );

  useLayoutEffect(() => {
    if (!cancelForNativeClose) return;
    cancelForNativeClose.current = () => {
      const job = active.current;
      if (job?.deciding) return false;
      active.current = null;
      if (job) retire(job, port);
      setView(null);
      setNotice(null);
      return true;
    };
    return () => {
      cancelForNativeClose.current = null;
    };
  }, [cancelForNativeClose, port]);

  useEffect(() => {
    if (phase === "review" && review) decline.current?.focus();
  }, [phase, review]);

  function canStart(accepting = false): boolean {
    try {
      editor.requireIdleForImport(accepting);
      setNotice(null);
      return true;
    } catch (error) {
      setNotice(messageOf(error));
      return false;
    }
  }

  function choose(file: File): void {
    if (!canStart()) return;
    const controller = new AbortController();
    let start: ReturnType<Editor["startImport"]>;
    try {
      start = editor.startImport(file.name, file.size, controller);
    } catch (error) {
      setNotice(messageOf(error));
      return;
    }

    const previous = active.current;
    const job: Job = { selection: start.selection, controller };
    const { signal } = controller;
    active.current = job;
    if (previous) retire(previous, port);
    setView({ state: "reading" });

    void start.reply
      .then(async ({ token }) => {
        if (active.current !== job) return;
        job.token = token;
        await uploadScore(file, token, port, signal);
        if (active.current !== job) return;
        setView({ state: "parsing" });
        const report = await reviewScore(token, port, signal);
        if (active.current === job) setView({ state: "review", report });
      })
      .catch((error: unknown) => {
        if (active.current !== job) return;
        active.current = null;
        retire(job, port);
        setView({ state: "failed", message: messageOf(error) });
      });
  }

  function close(): void {
    const job = active.current;
    if (job?.deciding) return;
    active.current = null;
    if (job) retire(job, port);
    setView(null);
    setNotice(null);
    focusScore();
  }

  function accept(report: ImportReport): void {
    const job = active.current;
    if (!job?.token || !report.editable || report.fatal > 0) return;
    if (!job.deciding && !canStart(true)) return;
    job.deciding = true;
    setView({ state: "accepting", report });
    void editor.acceptImport(job.token, report.source.displayName).then(
      ({ page }) => {
        if (active.current !== job) return;
        active.current = null;
        setNotice(null);
        if (page) {
          setView(null);
          if (!tabbed) focusScore();
        } else {
          setView({
            state: "failed",
            message: "A newer score superseded this import. Choose a score to refresh the editor.",
          });
        }
      },
      (error: unknown) => {
        if (active.current !== job) return;
        if (error instanceof ImportReplyLost) {
          setView({ state: "uncertain", report });
          setNotice(error.message);
        } else {
          active.current = null;
          retire(job, port);
          setNotice(null);
          setView({ state: "failed", message: messageOf(error) });
        }
      },
    );
  }

  return (
    <div className="import-control">
      <button
        type="button"
        aria-label="Import score…"
        disabled={!ready || deciding}
        onClick={() => {
          if (!input.current || !canStart()) return;
          picker.current = true;
          input.current.click();
        }}
      >
        Import score…
      </button>
      <input
        ref={input}
        type="file"
        aria-label="Score file"
        accept=".musicxml,.xml,.mxl,.gp,.gp5,.gpx,.gp7,.gp8"
        hidden
        onChange={({ currentTarget }) => {
          picker.current = false;
          const file = currentTarget.files?.[0];
          currentTarget.value = "";
          if (file) choose(file);
        }}
      />
      {(view || notice) && (
        <section
          ref={panel}
          className="import-review"
          aria-labelledby="import-heading"
          onKeyDown={(event) => {
            if (event.key === "Escape" && !deciding) {
              event.preventDefault();
              close();
            }
          }}
        >
          <h2 id="import-heading">Review score import</h2>
          {view?.state === "reading" && <p role="status">Reading file…</p>}
          {view?.state === "parsing" && <p role="status">Checking score…</p>}
          {view?.state === "accepting" && <p role="status">Opening score…</p>}
          {view?.state === "failed" && <p role="alert">{view.message}</p>}
          {notice && <p role="alert">{notice}</p>}
          {review && <Report report={review} managed={managed} tabbed={tabbed} />}
          <div className="import-actions">
            {!deciding && (
              <button ref={decline} type="button" onClick={close}>
                {phase === "review" ? "Decline" : phase === "failed" || !phase ? "Close" : "Cancel import"}
              </button>
            )}
            {review?.editable && review.fatal === 0 && phase !== "accepting" && (
              <button type="button" className="import-accept" onClick={() => accept(review)}>
                {phase === "uncertain" ? "Check import result" : "Open imported score"}
              </button>
            )}
          </div>
        </section>
      )}
    </div>
  );
}

const FORMATS = {
  musicXml: "MusicXML",
  mxl: "MXL",
  gp5: "Guitar Pro 5",
  gp6: "Guitar Pro 6",
  gp7: "Guitar Pro 7",
  gp8: "Guitar Pro 8",
  gpFamily: "Guitar Pro",
} as const;

function locationOf(location: ImportLocation | null): string {
  if (!location) return "";
  const { part, staff, voice, measure, element } = location;
  const parts = [
    part && `part ${part}`,
    staff && `staff ${staff}`,
    voice && `voice ${voice}`,
    measure && `measure ${measure}`,
    element && `element ${element}`,
  ].filter(Boolean);
  return parts.length ? ` (${parts.join(", ")})` : "";
}

function Report({
  report,
  managed,
  tabbed,
}: {
  readonly report: ImportReport;
  readonly managed: boolean;
  readonly tabbed: boolean | undefined;
}) {
  const { source, fatal, losses, omitted, diagnostics } = report;
  const reviewOnly = fatal === 0 && !report.editable;
  return (
    <>
      <p className="import-source">
        <strong>{source.displayName}</strong>
        <span>
          {FORMATS[source.format]} {source.version ?? "(version unknown)"}
        </span>
      </p>
      <p>
        {reviewOnly ? <strong>Review only</strong> : `${fatal} blocking ${fatal === 1 ? "issue" : "issues"}`} · {losses}{" "}
        {losses === 1 ? "loss" : "losses"}
      </p>
      {diagnostics.length > 0 && (
        <ul className="import-diagnostics">
          {diagnostics.map(({ severity, code, message, location, reviewOnlyCause }, index) => {
            const detail = `${severity === "fatal" ? "Blocked" : "Loss"} · ${message}${locationOf(location)}`;
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: an immutable report can contain identical diagnostics
              <li key={`${source.contentId}-${code}-${index}`}>
                {reviewOnlyCause ? <strong>{detail}</strong> : detail}
              </li>
            );
          })}
        </ul>
      )}
      {omitted > 0 && <p>{omitted} more diagnostics are included in the counts above.</p>}
      {report.editable && fatal === 0 ? (
        <>
          {report.capabilities.includes("gpPickStroke") && (
            <p>Preview does not distinguish upstrokes and downstrokes.</p>
          )}
          <p>
            {tabbed
              ? "Opening this score adds a new tab with its own Undo and Redo history."
              : managed
                ? "Opening this score leaves the current project and starts a fresh Undo and Redo history."
                : "Opening this score replaces the current unsaved score and its Undo and Redo history."}
          </p>
        </>
      ) : (
        <p>This score cannot be opened in this editor. The current score is still open.</p>
      )}
    </>
  );
}
