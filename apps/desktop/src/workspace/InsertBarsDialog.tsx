import type { ScoreWindow } from "@too-loud/notation-adapter";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { BAR_CONTEXT_METERS } from "../editor/editor.ts";
import { isSaveShortcut } from "../editor/keys.ts";
import type { BarInsertion, BarPoint } from "../session/protocol.ts";
import { meterName } from "./bar-context-values.ts";
import "./song-information.css";

export type InsertPlacement = "insertBefore" | "insertAfter";

export function InsertBarsDialog({
  from,
  to,
  score,
  onCancel,
  onApply,
}: {
  readonly from: BarPoint;
  readonly to: BarPoint;
  readonly score: ScoreWindow;
  readonly onCancel: () => void;
  readonly onApply: (placement: InsertPlacement, options: BarInsertion) => void;
}) {
  const [placement, setPlacement] = useState<InsertPlacement>("insertAfter");
  const [entered, setEntered] = useState("1");
  const [chosen, setChosen] = useState<string | null>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const composing = useRef(false);
  const title = useId();
  const range = useId();
  const feedback = useId();
  const count = /^\d+$/.test(entered) ? Number(entered) : NaN;
  const valid = Number.isSafeInteger(count) && count >= 1 && count <= 64;
  const edge = placement === "insertBefore" ? from : to;
  const neighbor = score.measures.find(({ measure, number }) => measure === edge.measure && number === edge.number);
  const inherited = neighbor?.meter ? meterName(neighbor.meter) : null;
  const meter = BAR_CONTEXT_METERS.find((option) => meterName(option) === (chosen ?? inherited));
  const scope = from.number === to.number ? `Bar ${from.number}` : `Bars ${from.number}–${to.number}`;

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    input.current?.focus({ preventScroll: true });
    return () => element?.close();
  }, []);

  function cancel() {
    if (!dialog.current?.open) return;
    dialog.current.close();
    onCancel();
  }

  return (
    <dialog
      className="song-information-dialog insert-bars-dialog"
      ref={dialog}
      aria-labelledby={title}
      aria-describedby={range}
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
          if (!event.repeat) cancel();
        }
        if (
          event.repeat &&
          (event.key === "Enter" || (event.key === " " && event.target instanceof HTMLButtonElement))
        ) {
          event.preventDefault();
        }
      }}
      onKeyUp={(event) => event.stopPropagation()}
      onCancel={(event) => {
        event.preventDefault();
        if (!composing.current) cancel();
      }}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (!valid || !meter || composing.current || !dialog.current?.open) return;
          dialog.current.close();
          onApply(placement, { count, meter });
        }}
      >
        <h2 id={title}>Insert bars</h2>
        <p id={range}>{score.parts.length > 1 ? `${scope} on all tracks` : scope}</p>
        <label>
          Placement
          <select
            value={placement}
            onChange={(event) =>
              setPlacement(event.currentTarget.value === "insertBefore" ? "insertBefore" : "insertAfter")
            }
          >
            <option value="insertBefore">Before {scope.toLowerCase()}</option>
            <option value="insertAfter">After {scope.toLowerCase()}</option>
          </select>
        </label>
        <label>
          Number of bars
          <input
            ref={input}
            type="text"
            inputMode="numeric"
            autoComplete="off"
            value={entered}
            aria-invalid={!valid}
            aria-describedby={feedback}
            onChange={(event) => setEntered(event.currentTarget.value)}
          />
        </label>
        <p className="song-information-status" id={feedback} role={valid ? "status" : "alert"}>
          {valid ? "" : "Enter a whole number from 1 to 64."}
        </p>
        <label>
          Time signature
          <select value={meter ? meterName(meter) : ""} onChange={(event) => setChosen(event.currentTarget.value)}>
            <option value="" disabled>
              {neighbor ? "Choose a supported time signature" : "Choose the time signature for the off-page edge"}
            </option>
            {BAR_CONTEXT_METERS.map((option) => (
              <option key={meterName(option)}>{meterName(option)}</option>
            ))}
          </select>
        </label>
        <div className="song-information-actions">
          <button type="button" onClick={cancel}>
            Cancel
          </button>
          <button type="submit" disabled={!valid || !meter}>
            Apply
          </button>
        </div>
      </form>
    </dialog>
  );
}
