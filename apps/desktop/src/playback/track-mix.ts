export type TrackMix = ReadonlyMap<
  string,
  { readonly muted: boolean; readonly solo: boolean; readonly volume: number; readonly pan: number }
>;
