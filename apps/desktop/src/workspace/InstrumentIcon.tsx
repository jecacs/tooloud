import type { Instrument } from "@too-loud/notation-adapter";

export function InstrumentIcon({ kind }: { readonly kind: Instrument["kind"] }) {
  return (
    <svg
      viewBox="0 0 32 32"
      width="32"
      height="32"
      aria-hidden="true"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
    >
      {kind === "fretted" ? (
        <path d="M17 13 27 3l2 2-10 10c1 3-.1 5-2.6 5.4-1.6.1-1.2 2.4-2.7 4.1-2.6 3.1-7.4 3-10 .2-2.8-3.1-2.7-7.4.4-10 1.7-1.5 4-1.1 4.1-2.7.4-2.5 2.4-3.6 5.4-2.6L17 13ZM9 21l6-6m-8 4 4 4" />
      ) : kind === "pitched" ? (
        <path d="M11 3v9a5 5 0 0 0 10 0V3m-5 14v12m-5 0h10M7 5v6m18-6v6" />
      ) : (
        <>
          <ellipse cx="16" cy="14" rx="12" ry="5" />
          <path d="M4 14v8c0 3 5.4 5 12 5s12-2 12-5v-8M6 17l5 8 5-6 5 6 5-8M8 4l9 9m7-9-5 6" />
        </>
      )}
    </svg>
  );
}
