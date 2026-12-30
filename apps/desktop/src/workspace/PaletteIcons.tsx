const strokes = {
  voices: "M4 8h16M4 14h16M8 11V4m7 13V9M8 11c-4-1-5 4-2 4 2 0 2-2 2-4m7 6c-4-1-5 4-2 4 2 0 2-2 2-4",
  layout: "M3 5v14M21 5v14M5 12h14m-11-3-3 3 3 3m8-6 3 3-3 3",
  lyrics: "M4 13h3l4 4V7L7 11H4zm11-3h5m-5 4h5m-5 4h5",
  diagram: "M5 4h14v16H5zm0 5h14m-14 5h14m-9-10v16m4-16v16",
  clef: "M14 20c1 3-3 4-4 1m4-1-3-14c-1-4 5-6 5-2 0 3-9 7-9 12 0 5 10 5 10 0 0-3-6-4-6-1",
  key: "M8 5 6 19m6-14-2 14M4 11l10-2m-11 7 10-2m6-7-1 9m3-10-1 9m-3-5 5-1m-6 4 5-1",
  meter: "M12 3 8 8h7m-2-5v7M7 12h10m-5 2-4 5h7m-2-5v7",
  swing:
    "M4 17v-6l6-1v6m-6 1c-4-1-4 4-1 3 1 0 1-2 1-3m6-1c-4-1-4 4-1 3 1 0 1-2 1-3m3-4h3m-3 3h3m4 3v-8l3 2m-3 6c-4-1-4 4-1 3 1 0 1-2 1-3",
  barline: "M12 4v16",
  doubleBarline: "M9 4v16m6-16v16",
  repeatStart: "M7 4v16m4-16v16m5-11h.5m-.5 6h.5",
  repeatEnd: "M17 4v16m-4-16v16M7 9h.5M7 15h.5",
  ending: "M4 18V6h16M8 10l2-1v7m-2 0h4",
  coda: "M4 12h16M12 4v16m6-8a6 6 0 1 1-12 0 6 6 0 1 1 12 0",
  dot: "M11.5 12h1",
  doubleDot: "M7 12h1m8 0h1",
  triplet: "M2.5 14V9h5m9 0h5v5M10 6h4l-2.5 3c3-.5 3.8 3.8.9 4.2-.9.1-1.6-.2-2.2-.8",
  tie: "M4 13c4 6 12 6 16 0M5 9h3m8 0h3",
  removeIncomingTie: "M4 16c5 4 11 3 15-3m-3-4h5m-13-3 5 5m0-5-5 5",
  natural: "M8 4v13l7-2v5m0-14v6l-7 2",
  fermata: "M3 15a9 9 0 0 1 18 0m-9-1h.5",
  crescendo: "M21 6 3 12l18 6",
  diminuendo: "M3 6l18 6-18 6",
  dead: "m6 6 12 12M6 18 18 6",
  staccato: "M11 12h2",
  accent: "m5 7 14 5-14 5",
  heavyAccent: "m6 16 6-9 6 9",
  tenuto: "M5 12h14",
  ghost: "M7 6c-4 3-4 9 0 12m10-12c4 3 4 9 0 12m-6-6h2",
  slide: "M4 18 20 6",
  bend: "M6 18c6 0 11-2 11-12m-3 3 3-3 3 3",
  slightVibrato: "M3 12q3-4 6 0t6 0 6 0",
  wideVibrato: "M3 12q3-11 6 0t6 0 6 0",
  slightTremoloBarVibrato: "M3 10q3-4 6 0t6 0 6 0M5 18h14",
  wideTremoloBarVibrato: "M3 9q3-11 6 0t6 0 6 0M5 18h14",
  legatoSlide: "M4 18 20 6M4 12Q10 1 17 4",
  hammerOn: "M7 6v11m10-11v11M7 11h10",
  pullOff: "M8 18V6h6a3 3 0 0 1 0 6H8",
  harmonic: "m12 5 8 7-8 7-8-7z",
  artificialHarmonic: "m15 4 6 6-6 6-6-6zM4 19h4",
  tremoloEighth: "M12 4v16m-6-5 12-6",
  tremoloSixteenth: "M12 3v18m-6-6 12-6m-12 11 12-6",
  tremoloThirtySecond: "M12 2v20m-6-8 12-6m-12 10 12-6m-12 10 12-6",
  downstroke: "M6 17V7h12v10m-12-7h12",
  scale: "M4 5h16v14H4zm0 7h16M9 5v14m6-14v14M6 8h.4m5 8h.4m6-8h.4",
  section: "M4 4h16v16H4zm4 13 4-10 4 10m-6-4h4",
  clock: "M12 7v5l3 2m5-2a8 8 0 1 1-16 0 8 8 0 1 1 16 0",
  stemUp: "M15 16V4m0 12c-4-1-8 2-5 4 2 1 5-1 5-4",
  stemDown: "M9 8v12m0-12c4 1 8-2 5-4-2-1-5 1-5 4",
  beams: "M8 17V7l11-2v11M8 10l11-2M8 17c-4-1-7 3-4 4 2 1 4-1 4-4m11-1c-4-1-7 3-4 4 2 1 4-1 4-4",
  tempo: "M9 16V5m0 11c-4-1-7 3-4 4 2 1 4-1 4-4m4-5h7m-7 4h7",
  masterLevel: "M7 10V4l3 3 3-3v6M4 20v-3m5 3v-5m5 5v-7m5 7V9",
  masterPan: "M7 10V4l3 3 3-3v6M4 20v-7m5 7v-4m5 4v-3m5 3v-7",
  trackLevel: "M4 19v-5m5 5v-8m5 8V8m5 11V5",
  trackPan: "M4 19V8m5 11v-7m5 7v-4m5 4V8",
} as const;

export type PaletteGlyphName = keyof typeof strokes;

export function PaletteGlyph({ name }: { readonly name: PaletteGlyphName }) {
  return (
    <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true" focusable="false">
      <path
        d={strokes[name]}
        fill="none"
        stroke="currentColor"
        strokeWidth={name === "staccato" || name === "dot" || name === "doubleDot" ? 3 : 1.65}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}
