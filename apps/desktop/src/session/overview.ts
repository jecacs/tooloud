import type { Name, ScoreWindow } from "@too-loud/notation-adapter";
import type { BarPoint } from "./protocol.ts";

export interface OverviewCall {
  readonly session: Name;
  readonly revision: string;
  readonly first: number;
  readonly count: number;
}

export interface Overview {
  readonly session: Name;
  readonly revision: string;
  readonly measureCount: number;
  readonly measures: readonly OverviewMeasure[];
  readonly parts: readonly OverviewPart[];
}

export type OverviewMeasure = BarPoint & { readonly section?: string };

export interface OverviewPart {
  readonly part: Name;
  readonly bars: readonly OverviewBar[];
}

export interface OverviewBar {
  readonly pitches: number;
  readonly percussion: number;
  readonly rests: number;
}

export interface OverviewState extends OverviewCall {
  readonly status: "loading" | "ready" | "error";
  readonly data: Overview | null;
}

export interface OverviewChannel {
  readonly subscribe: (listener: () => void) => () => void;
  readonly snapshot: () => OverviewState | null;
  readonly show: (score: ScoreWindow, first: number) => void;
  readonly hide: () => void;
  readonly retry: () => void;
}

export function overviewWidth(parts: number): number {
  return Math.min(256, Math.floor(4096 / parts));
}
