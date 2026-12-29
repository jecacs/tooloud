import type { RepeatSection, ScoreWindow } from "./contract.ts";

/** Checks the repeat fields of a score whose written grid has already been checked. */
export function validRepeatProjection(score: ScoreWindow): boolean {
  const { nonlinearForm, repeatEditing, repeatSections, measures, measureCount } = score;
  if (
    (Object.hasOwn(score, "repeatEditing") && repeatEditing !== true) ||
    (Object.hasOwn(score, "nonlinearForm") && nonlinearForm !== "repeat" && nonlinearForm !== "other") ||
    (nonlinearForm === "other" && repeatEditing === true)
  )
    return false;
  const hasSections = Object.hasOwn(score, "repeatSections");
  if (nonlinearForm !== "repeat") return !hasSections;

  const first = measures[0]?.number;
  const last = measures.at(-1)?.number;
  if (!ordinal(first, measureCount) || !ordinal(last, measureCount) || first > last) return false;
  if (!hasSections) return first > 1 || last < measureCount;
  if (!Array.isArray(repeatSections) || repeatSections.length === 0 || repeatSections.length > measures.length)
    return false;

  // Every disjoint group must cover at least one bar of the window.
  let previousEnd = 0;
  for (const section of repeatSections as readonly unknown[]) {
    if (!validRepeatSection(section, measureCount) || section.start <= previousEnd || section.start > last)
      return false;
    const end = section.kind === "counted" ? section.end : section.last;
    if (end < first) return false;
    previousEnd = end;
  }
  return true;
}

/** Checks a whole group's shape and written extent against the score's bar count. */
export function validRepeatSection(value: unknown, measureCount: number): value is RepeatSection {
  if (!Number.isSafeInteger(measureCount) || measureCount < 1) return false;
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const section = value as Record<string, unknown>;
  if (!hasFields(section, "kind", "start") || !ordinal(section.start, measureCount)) return false;
  if (section.kind === "counted") {
    return (
      Object.keys(section).length === 4 &&
      hasFields(section, "end", "times") &&
      ordinal(section.end, measureCount) &&
      section.end >= section.start &&
      ordinal(section.times, 255) &&
      section.times >= 2
    );
  }
  return (
    section.kind === "alternate" &&
    Object.keys(section).length === 5 &&
    hasFields(section, "first", "second", "last") &&
    ordinal(section.first, measureCount) &&
    ordinal(section.second, measureCount) &&
    ordinal(section.last, measureCount) &&
    section.start < section.first &&
    section.first < section.second &&
    section.second <= section.last
  );
}

function hasFields(section: object, ...fields: string[]): boolean {
  return fields.every((field) => Object.hasOwn(section, field));
}

function ordinal(value: unknown, limit: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 1 && value <= limit;
}
