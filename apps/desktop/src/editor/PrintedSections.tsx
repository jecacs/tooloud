import type { Box, Shown } from "@too-loud/notation-adapter";
import { useRef } from "react";
import type { BarPoint } from "../session/protocol.ts";
import type { EditorState } from "./editor.ts";
import { sectionLabelError } from "./section-label.ts";
import "./printed-sections.css";

export interface PrintedSection {
  readonly index: number;
  readonly at: BarPoint;
  readonly label: string;
  readonly ink: SVGTextElement;
  readonly box: Box;
}

export interface PrintedSectionTarget {
  readonly at: BarPoint;
  readonly button: HTMLButtonElement;
  readonly isCurrent: (state: EditorState) => boolean;
}

/** Read the renderer's numeric section groups once, while their exact drawing is installed. */
export function printedSections(host: HTMLElement, shown: Shown): readonly PrintedSection[] {
  const page = host.parentElement;
  const { measures, measureCount } = shown.score;
  if (!page || !measures.some(({ section }) => section)) return [];

  const origin = page.getBoundingClientRect();
  const groups = new Map<number, SVGGElement | null>();
  for (const group of host.querySelectorAll<SVGGElement>('svg g[class*="tl-section-"]')) {
    const classes = Array.from(group.classList).filter((name) => name.startsWith("tl-section-"));
    const match = classes.length === 1 && /^tl-section-(0|[1-9]\d*)$/u.exec(classes[0] ?? "");
    if (!match) continue;
    const index = Number(match[1]);
    if (Number.isSafeInteger(index) && index < measures.length) {
      groups.set(index, groups.has(index) ? null : group);
    }
  }

  return measures.flatMap(({ measure, number, section }, index) => {
    const group = groups.get(index);
    const ink = group?.firstElementChild;
    if (
      !(ink instanceof SVGTextElement) ||
      group?.childElementCount !== 1 ||
      !ink.textContent?.trim() ||
      typeof section !== "string" ||
      sectionLabelError(section) ||
      !measure ||
      !Number.isSafeInteger(number) ||
      number < 1 ||
      number > measureCount
    )
      return [];

    const { left, top, width, height } = ink.getBoundingClientRect();
    const [x, y] = [left - origin.left, top - origin.top];
    return width > 0 && height > 0 && [x, y, width, height].every(Number.isFinite)
      ? [{ index, at: { measure, number }, label: section, ink, box: { x, y, width, height } }]
      : [];
  });
}

export function PrintedSectionButton({
  section,
  state,
  disabled,
  isCurrent,
  onEdit,
}: {
  readonly section: PrintedSection;
  readonly state: EditorState;
  readonly disabled: boolean;
  readonly isCurrent: (target: EditorState, button: HTMLButtonElement) => boolean;
  readonly onEdit: (target: PrintedSectionTarget) => void;
}) {
  const pressed = useRef<EditorState | null>(null);
  const { x, y, width, height } = section.box;
  return (
    <button
      type="button"
      className="printed-section"
      data-score-temporary=""
      style={{ left: x, top: y, width, height }}
      aria-label={`Edit section at bar ${section.at.number}`}
      aria-description={section.label}
      aria-haspopup="dialog"
      aria-disabled={disabled || undefined}
      tabIndex={disabled ? -1 : undefined}
      onPointerDown={(event) => {
        event.preventDefault();
        event.stopPropagation();
        pressed.current = event.button === 0 && !disabled && isCurrent(state, event.currentTarget) ? state : null;
      }}
      onPointerCancel={() => {
        pressed.current = null;
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        event.stopPropagation();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Enter" && event.key !== " ") return;
        event.stopPropagation();
        if (disabled || event.repeat || event.nativeEvent.isComposing) event.preventDefault();
      }}
      onClick={(event) => {
        event.stopPropagation();
        const from = pressed.current;
        pressed.current = null;
        if (
          disabled ||
          (event.detail > 0 && from !== state) ||
          event.altKey ||
          event.ctrlKey ||
          event.metaKey ||
          event.shiftKey
        )
          return;
        const button = event.currentTarget;
        if (isCurrent(state, button)) {
          onEdit({ at: section.at, button, isCurrent: (target) => isCurrent(target, button) });
        }
      }}
    />
  );
}
