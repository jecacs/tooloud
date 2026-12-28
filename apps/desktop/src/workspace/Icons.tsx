import type { NoteBase } from "@too-loud/notation-adapter";

const STROKES = {
  mark: "M3 5.5h18M3 10.5h18M3 15.5h18M3 20.5h18M9 17V7l7-1.5v9.5",
  palette: "M3 5h18v14H3zM8 5v14",
  inspector: "M3 5h18v14H3zM16 5v14",
  global: "M3 5h18v14H3zM3 14h18",
  minus: "M5 12h14",
  plus: "M5 12h14M12 5v14",
  undo: "M3.5 10 8 5.5m-4.5 4.5H15a5 5 0 0 1 0 10h-3M3.5 10 8 14.5",
  redo: "M20.5 10 16 5.5m4.5 4.5H9a5 5 0 0 0 0 10h3m8.5-10L16 14.5",
  first: "M5 6v12m13-11-9 5 9 5z",
  previous: "m15 6-7 6 7 6",
  next: "m9 6 7 6-7 6",
  loop: "M19 9V5m0 4h-4m4 0a7.5 7.5 0 0 0-13-1.5M5 15v4m0-4h4m-4 0a7.5 7.5 0 0 0 13 1.5",
  countIn: "M6 4h12M6 20h12M7.5 4v3l9 10v3m0-16v3l-9 10v3",
  metronome: "M4 20 9 5h6l5 15zM12 16l5.5-9m-4 3 4 2.5",
  staff: "M3 5h18M3 8.5h18M3 12h18M3 15.5h18M3 19h18",
  rest: "m10 3 6 8-7 4 5 6c-5-4-7-2-5 0",
  sharp: "M10 3 8 21m8-18-2 18M5 10l14-3M5 17l14-3",
  flat: "M9 3v17c1.5-1 6-4 6-7 0-2-3-2-6 0",
  up: "m6 11 6-6 6 6m-6-6v14",
  down: "m6 13 6 6 6-6m-6 6V5",
  stringUp: "M3 6h5M3 12h5M3 18h5m5-7 3.5-4 3.5 4m-3.5-4v11",
  stringDown: "M3 6h5M3 12h5M3 18h5m5-5 3.5 4 3.5-4m-3.5 4V6",
  confirm: "m5 12 4.5 4.5L19 7",
  chord: "M13 18V4M15.5 7.5h6m-3-3v6",
  remove: "M7 6h10m-8 0V4h6v2M5 7h14m-12 0 1 13h8l1-13m-7 3v7m4-7v7",
  previousBar: "M5 4v16m13-14-7 6 7 6",
  nextBar: "M19 4v16M6 6l7 6-7 6",
  document: "M6 3.5h8l4 4v13H6zM14 3.5v4h4M9 12h6m-6 4h6",
  library: "M4 5.5h4v13H4zM10 5.5h4v13h-4zM16 6l3-1 3 12-3 1z",
} as const;

export type IconName = keyof typeof STROKES | "play" | "stop";

export function Icon({ name }: { readonly name: IconName }) {
  return (
    <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true" focusable="false">
      {name === "play" || name === "stop" ? (
        <path d={name === "play" ? "M7 4.5 19 12 7 19.5z" : "M6 6h12v12H6z"} fill="currentColor" />
      ) : (
        <path
          d={STROKES[name]}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.7"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      )}
      {name === "mark" && (
        <path d="M9 16c-6-1-6 5-2 4 2-.4 3-2 2-4m7-2c-6-1-6 5-2 4 2-.4 3-2 2-4" fill="currentColor" />
      )}
      {name === "chord" && (
        <path d="M13 16c-7-1-8 6-3 5 2-.4 4-2.5 3-5m0-6c-7-1-8 6-3 5 2-.4 4-2.5 3-5" fill="currentColor" />
      )}
    </svg>
  );
}

const FLAGS: Partial<Record<NoteBase, number>> = {
  eighth: 1,
  sixteenth: 2,
  thirtySecond: 3,
  sixtyFourth: 4,
  hundredTwentyEighth: 5,
};

/** A plain note, drawn here so that the buttons need no font. */
export function NoteIcon({ base }: { readonly base: NoteBase }) {
  const open = base === "whole" || base === "half";
  const flags = FLAGS[base] ?? 0;
  const spacing = flags > 3 ? 2.7 : 4;
  return (
    <svg viewBox="0 0 20 26" width="16" height="20" aria-hidden="true" focusable="false">
      <ellipse
        cx="8"
        cy="20"
        rx="4.7"
        ry="3.2"
        transform="rotate(-20 8 20)"
        fill={open ? "none" : "currentColor"}
        stroke="currentColor"
        strokeWidth="1.8"
      />
      {base !== "whole" && <path d="M12.6 18.6V2.5" stroke="currentColor" strokeWidth="1.7" />}
      {Array.from({ length: flags }, (_, flag) => (
        <path
          // biome-ignore lint/suspicious/noArrayIndexKey: the flags never change places
          key={flag}
          d={`M12.6 ${2.6 + flag * spacing}c.4 3 4.8 3.4 4.2 7.6`}
          fill="none"
          stroke="currentColor"
          strokeWidth="1.8"
        />
      ))}
    </svg>
  );
}
