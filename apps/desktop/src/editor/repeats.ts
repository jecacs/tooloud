import {
  type BarView,
  type Name,
  type RepeatSection,
  type ScoreWindow,
  validRepeatProjection,
  validRepeatSection,
  validScoreTransitions,
} from "@too-loud/notation-adapter";
import type { BarPoint, Edit, Page, RepeatSectionEdit } from "../session/protocol.ts";
import { barContextDirty, sameBarClipboard } from "./bar-context.ts";

export type RepeatTool = "repeatStart" | "repeatEnd" | "ending";

export interface RepeatDraft extends BarPoint {
  readonly session: Name;
  readonly revision: string;
  readonly staff: Name;
  readonly voice: number;
  readonly tool: RepeatTool;
  readonly measureCount: number;
  readonly existing: RepeatSection | null;
}

const endOf = (section: RepeatSection) => (section.kind === "counted" ? section.end : section.last);

export function repeatAt(score: ScoreWindow, number: number): RepeatSection | undefined {
  return score.repeatSections?.find((section) => section.start <= number && number <= endOf(section));
}

export function isRepeatEdit(edit: Edit | undefined): edit is RepeatSectionEdit {
  return edit?.do === "setRepeatSection";
}

function sameSection(left: RepeatSection, right: RepeatSection): boolean {
  if (left.start !== right.start) return false;
  if (left.kind === "counted") return right.kind === "counted" && left.end === right.end && left.times === right.times;
  return (
    right.kind === "alternate" && left.first === right.first && left.second === right.second && left.last === right.last
  );
}

function sameSections(left: readonly RepeatSection[], right: readonly RepeatSection[]): boolean {
  return (
    left.length === right.length &&
    left.every((section, index) => {
      const other = right[index];
      return other !== undefined && sameSection(section, other);
    })
  );
}

export function repeatEdit(basis: RepeatDraft, choice: RepeatSection | "off"): RepeatSectionEdit | string {
  const { existing, measure, number, staff, measureCount } = basis;
  if (choice === "off") {
    if (!existing) return "This bar does not belong to a repeat section.";
  } else {
    if (!validRepeatSection(choice, measureCount))
      return "Enter an ordered range of written bars and a valid repeat count.";
    if (number < choice.start || number > endOf(choice))
      return `Include the selected bar ${number} in the repeat section.`;
    if (existing && sameSection(choice, existing)) return "The repeat section is unchanged.";
  }
  return Object.freeze({
    do: "setRepeatSection",
    staff,
    at: Object.freeze({ measure, number }),
    ...(existing ? { replace: existing.start } : {}),
    section: choice === "off" ? choice : Object.freeze({ ...choice }),
  });
}

/** Validate the written grid before interpreting any repeat extents. */
export function validRepeatWindow(score: ScoreWindow): boolean {
  if (!Array.isArray(score?.measures) || !Number.isSafeInteger(score.measureCount)) return false;
  const first = score.measures[0]?.number;
  if (
    first === undefined ||
    !Number.isSafeInteger(first) ||
    first < 1 ||
    first + score.measures.length - 1 > score.measureCount
  )
    return false;
  const names = new Set<Name>();
  for (const [index, bar] of score.measures.entries()) {
    if (bar?.number !== first + index || typeof bar.measure !== "string" || !bar.measure || names.has(bar.measure))
      return false;
    names.add(bar.measure);
  }
  return validRepeatProjection(score);
}

/** The written repeat window must be checked before interpreting its transition metadata. */
export function validRepeatTransitions(score: ScoreWindow): boolean {
  if (score.nonlinearForm !== "repeat") return true;
  try {
    return validScoreTransitions(score);
  } catch {
    return false;
  }
}

function groupsIn(source: ScoreWindow, target: ScoreWindow): readonly RepeatSection[] {
  const first = target.measures[0]?.number;
  const last = target.measures.at(-1)?.number;
  if (first === undefined || last === undefined) return [];
  return source.repeatSections?.filter((section) => section.start <= last && endOf(section) >= first) ?? [];
}

/** Compare complete groups that reach both windows, including groups bridging a page break. */
export function repeatWindowsAgree(left: ScoreWindow, right: ScoreWindow): boolean {
  return (
    left.measureCount === right.measureCount &&
    left.repeatEditing === right.repeatEditing &&
    left.nonlinearForm === right.nonlinearForm &&
    left.tieEditingUnavailable === right.tieEditingUnavailable &&
    sameSections(groupsIn(left, right), groupsIn(right, left))
  );
}

/** Preserve musical content and context while allowing admission hints to change with the form. */
function writtenBar({
  meterEdit: _meter,
  keyEdit: _key,
  clefEdit: _clef,
  inheritedKey: _oldKey,
  inheritedClef: _oldClef,
  voices,
  ...bar
}: BarView) {
  return {
    ...bar,
    voices: voices.map(({ cells, ...voice }) => ({
      ...voice,
      cells: cells.map((cell) =>
        cell.kind === "notes"
          ? {
              ...cell,
              notes: cell.notes.map(
                ({
                  tieCandidate: _tie,
                  transitionCandidate: _transition,
                  tieMusicXmlIncomingLimited: _incoming,
                  tieMusicXmlOutgoingLimited: _outgoing,
                  ...tone
                }) => tone,
              ),
            }
          : cell,
      ),
    })),
  };
}

function writtenParts(score: ScoreWindow) {
  return score.parts.map(({ staves, ...part }) => ({
    ...part,
    staves: staves.map(({ staff, bars }) => ({ staff, bars: bars.map(writtenBar) })),
  }));
}

export function matchesRepeatProjection(
  before: Page,
  after: Page,
  edit: RepeatSectionEdit,
  checkedClipboard: boolean,
): boolean {
  const original = before.score;
  const current = after.score;
  const sections = (original.repeatSections ?? []).filter(({ start }) => start !== edit.replace);
  if (edit.section !== "off") sections.push(edit.section);
  sections.sort((left, right) => left.start - right.start);
  const same = (left: unknown, right: unknown) => JSON.stringify(left) === JSON.stringify(right);
  const dirty = barContextDirty(after);
  return (
    current.repeatEditing === true &&
    current.nonlinearForm !== "other" &&
    sameSections(sections, current.repeatSections ?? []) &&
    (!current.nonlinearForm || current.tieEditingUnavailable === true) &&
    after.staff === before.staff &&
    after.staff === edit.staff &&
    after.voice === before.voice &&
    before.stops.some(({ measure, number }) => measure === edit.at.measure && number === edit.at.number) &&
    ((!before.project && !before.tabbed) || dirty === true || (dirty === false && barContextDirty(before) === true)) &&
    (checkedClipboard || sameBarClipboard(before.clipboard, after.clipboard)) &&
    before.constantQuarterTempo === after.constantQuarterTempo &&
    same(before.songMetadata, after.songMetadata) &&
    same(writtenParts(original), writtenParts(current))
  );
}
