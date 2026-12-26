import { useId, useLayoutEffect, useRef, useState } from "react";
import type { Editor, SectionDraft, TextEditResult } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import { sectionLabelError } from "../editor/section-label.ts";
import "./song-information.css";

export function SectionDialog({
  editor,
  basis,
  onClose,
  restoreFocus,
}: {
  readonly editor: Editor;
  readonly basis: SectionDraft;
  readonly onClose: () => void;
  readonly restoreFocus: () => void;
}) {
  const [label, setLabel] = useState(basis.label);
  const [pending, setPending] = useState(false);
  const [result, setResult] = useState<Exclude<TextEditResult, { kind: "applied" }> | null>(null);
  const [inputError, setInputError] = useState<string | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const status = useRef<HTMLParagraphElement>(null);
  const submitting = useRef(false);
  const composing = useRef(false);
  const heading = useId();
  const bar = useId();
  const feedback = useId();
  const uncertain = result?.kind === "uncertain";
  const retired = result?.kind === "conflict" || result?.kind === "blocked";
  const invalid = inputError ?? sectionLabelError(label);
  const canApply = !invalid && label !== basis.label;
  const validation = label !== basis.label || inputError ? invalid : null;

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    input.current?.focus({ preventScroll: true });
    return () => {
      const focused = document.activeElement;
      const ownedFocus = focused === document.body || Boolean(element?.contains(focused));
      element?.close();
      if (ownedFocus) restoreFocus();
    };
  }, [restoreFocus]);

  function close() {
    if (!submitting.current && editor.finishSection(basis)) onClose();
  }

  async function submit(action: "apply" | "remove" | "check") {
    if (submitting.current || composing.current || retired) return;
    if (uncertain ? action !== "check" : action === "check") return;
    if (action === "apply" && !canApply) return;
    if (action === "remove" && !basis.label) return;
    submitting.current = true;
    setPending(true);
    setResult(null);
    status.current?.focus();
    try {
      const answer =
        action === "check"
          ? await editor.checkSection(basis)
          : await editor.applySection(basis, action === "remove" ? "" : label);
      if (answer.kind === "applied" && editor.finishSection(basis)) onClose();
      else if (answer.kind !== "applied") setResult(answer);
    } finally {
      submitting.current = false;
      setPending(false);
    }
  }

  function rejectMultiline(text: string) {
    if (submitting.current || uncertain || retired || !/[\r\n]/u.test(text)) return false;
    if (result?.kind === "refused") setResult(null);
    setInputError("Remove the line breaks and enter a single line.");
    return true;
  }

  return (
    <dialog
      className="song-information-dialog"
      ref={dialog}
      aria-labelledby={heading}
      aria-describedby={bar}
      onCompositionStart={() => {
        composing.current = true;
      }}
      onCompositionEnd={() => {
        composing.current = false;
      }}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.nativeEvent.isComposing || composing.current) return;
        if (isSaveShortcut(event.nativeEvent)) event.preventDefault();
        if (event.key === "Escape") {
          event.preventDefault();
          if (!event.repeat) close();
        }
        if (event.repeat && (event.key === "Enter" || (event.key === " " && event.target instanceof HTMLButtonElement)))
          event.preventDefault();
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        if (!composing.current) close();
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void submit("apply");
        }}
      >
        <h2 id={heading}>Section</h2>
        <p id={bar}>Bar {basis.at.number}</p>
        <label>
          Name
          <input
            ref={input}
            type="text"
            name="section"
            dir="auto"
            autoComplete="off"
            spellCheck={false}
            value={label}
            aria-invalid={Boolean(validation)}
            aria-describedby={feedback}
            readOnly={pending || uncertain || retired}
            onChange={(event) => {
              setLabel(event.currentTarget.value);
              setInputError(null);
              if (result?.kind === "refused") setResult(null);
            }}
            onPaste={(event) => {
              if (rejectMultiline(event.clipboardData.getData("text"))) event.preventDefault();
            }}
            onDrop={(event) => {
              if (rejectMultiline(event.dataTransfer.getData("text"))) event.preventDefault();
            }}
          />
        </label>
        <p
          className="song-information-status"
          id={feedback}
          ref={status}
          tabIndex={-1}
          role={result || validation ? "alert" : "status"}
        >
          {pending ? "Checking section marker…" : (result?.message ?? validation)}
        </p>
        <div className="song-information-actions">
          {!uncertain && !retired && (
            <button type="button" onClick={() => void submit("remove")} disabled={pending || !basis.label}>
              Remove
            </button>
          )}
          <button type="button" onClick={close} disabled={pending || uncertain}>
            {retired ? "Close" : "Cancel"}
          </button>
          {!uncertain && !retired && (
            <button type="submit" disabled={pending || !canApply}>
              OK
            </button>
          )}
          {uncertain && (
            <button type="button" onClick={() => void submit("check")} disabled={pending}>
              Check edit result
            </button>
          )}
        </div>
      </form>
    </dialog>
  );
}
