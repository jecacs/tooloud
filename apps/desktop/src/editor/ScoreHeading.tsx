import type { Instrument } from "@too-loud/notation-adapter";
import type { CSSProperties, ReactNode } from "react";
import type { SongMetadata } from "../session/protocol.ts";
import { pitchText } from "./words.ts";
import "./score-heading.css";

interface Props {
  readonly track: string;
  readonly instrument: Instrument;
  readonly tempo: string | null | undefined;
  readonly scale: number;
  readonly metadata?: SongMetadata | undefined;
  readonly tuneElectric?: ReactNode;
}

export function ScoreHeading({ track, instrument, tempo, scale, metadata, tuneElectric }: Props) {
  const { title, artist, author } = metadata ?? {};
  return (
    <section
      className="score-heading"
      aria-label="Score heading"
      style={{ "--score-heading-scale": scale } as CSSProperties}
    >
      {(title || artist || author) && (
        <div className="score-heading-credits">
          {title && (
            <h1 className="score-heading-title" dir="auto">
              {title}
            </h1>
          )}
          {artist && (
            <p className="score-heading-artist" dir="auto">
              {artist}
            </p>
          )}
          {author && (
            <p className="score-heading-author">
              Music by <bdi>{author}</bdi>
            </p>
          )}
        </div>
      )}
      <p className="score-heading-track">{track}</p>
      <div className="score-heading-facts">
        {instrument.kind === "fretted" && (
          <>
            {tuneElectric ?? <span>Tuning {instrument.strings.map(({ open }) => pitchText(open)).join(" ")}</span>}
            {instrument.capo > 0 && <span>Capo {instrument.capo}</span>}
          </>
        )}
        {tempo !== undefined && <span>{tempo === null ? "Variable tempo" : `♩ = ${tempo}`}</span>}
      </div>
    </section>
  );
}
