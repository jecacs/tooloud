import type { ScoreWindow } from "@too-loud/notation-adapter";
import type { Overview, OverviewCall, OverviewMeasure } from "../session/overview.ts";
import { overviewWidth } from "../session/overview.ts";
import { isMac } from "./keys.ts";

export type SectionDirection = -1 | 1;

type SectionKey = Pick<
  KeyboardEvent,
  "key" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey" | "defaultPrevented" | "repeat"
> &
  Partial<Pick<KeyboardEvent, "isComposing">> & { readonly nativeEvent?: Pick<KeyboardEvent, "isComposing"> };

export function sectionDirection(event: SectionKey, mac = isMac): SectionDirection | null {
  const command = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (
    event.defaultPrevented ||
    event.isComposing ||
    event.nativeEvent?.isComposing ||
    event.repeat ||
    event.shiftKey ||
    !event.altKey ||
    !command
  ) {
    return null;
  }
  if (event.key === "ArrowLeft") return -1;
  return event.key === "ArrowRight" ? 1 : null;
}

interface WrittenWindow {
  readonly bars: readonly OverviewMeasure[];
  readonly summary: Overview | null;
}

/** Scan in written order, strictly beyond the origin and up to the inclusive limit. */
export async function* writtenBarWindows(
  score: ScoreWindow,
  origin: number,
  limit: number,
  read: (call: OverviewCall) => Promise<Overview | null>,
): AsyncGenerator<WrittenWindow> {
  const direction = origin < limit ? 1 : -1;
  const visible = score.measures.filter(
    ({ number }) => (number - origin) * direction > 0 && (limit - number) * direction >= 0,
  );
  if (direction === -1) visible.reverse();
  if (visible.length) yield { bars: visible, summary: null };

  const width = overviewWidth(score.parts.length);
  for (let next = (visible.at(-1)?.number ?? origin) + direction; (limit - next) * direction >= 0; ) {
    const count = Math.min(width, Math.abs(limit - next) + 1);
    if (count < 1) throw new Error("Score overview is unavailable.");
    const first = direction === 1 ? next : next - count + 1;
    const summary = await read({ session: score.session, revision: score.revision, first, count });
    if (!summary) return;
    yield { bars: direction === 1 ? summary.measures : summary.measures.toReversed(), summary };
    next += count * direction;
  }
}
