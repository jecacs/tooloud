import { type Bend, isBend, type Name, type ScoreWindow } from "@too-loud/notation-adapter";

export const BEND_PRESETS = [
  {
    label: "Bend",
    points: [
      [0, 0],
      [50, 4],
      [100, 4],
    ],
  },
  {
    label: "Pre-bend",
    points: [
      [0, 4],
      [100, 4],
    ],
  },
  {
    label: "Release",
    points: [
      [0, 4],
      [100, 0],
    ],
  },
  {
    label: "Bend and release",
    points: [
      [0, 0],
      [50, 4],
      [100, 0],
    ],
  },
] as const satisfies readonly { readonly label: string; readonly points: Bend }[];

export function ownBend(bend: Bend): Bend {
  return Object.freeze(bend.map(([time, height]) => Object.freeze([time, height] as const)));
}

export function sameBend(left: Bend | undefined, right: Bend | undefined): boolean {
  return (
    left === right ||
    (left !== undefined &&
      right !== undefined &&
      left.length === right.length &&
      left.every(([time, height], index) => time === right[index]?.[0] && height === right[index]?.[1]))
  );
}

export function bendPeak(bend: Bend): number {
  return Math.max(...bend.map(([, height]) => height));
}

export function bendText(bend: Bend): string {
  const points = bend.map(([time, height]) => `${time}% / +${height / 2}`).join(" → ");
  return `${points} semitones`;
}

/** Match all written tones and attacks, allowing the host to recompute offered links. */
export function matchesBendProjection(
  before: ScoreWindow,
  after: ScoreWindow,
  note: Name,
  bend: Bend | "off",
): boolean {
  if (before.tieEditingUnavailable !== after.tieEditingUnavailable) return false;
  const expected = bend === "off" ? undefined : bend;
  let matches = 0;
  const parts = (score: ScoreWindow, received: boolean) =>
    score.parts.map(({ staves, ...part }) => ({
      ...part,
      staves: staves.map(({ bars, ...staff }) => ({
        ...staff,
        bars: bars.map(({ voices, ...bar }) => ({
          ...bar,
          voices: voices.map(({ cells, ...voice }) => ({
            ...voice,
            cells: cells.map((cell) =>
              cell.kind !== "notes"
                ? cell
                : {
                    ...cell,
                    notes: cell.notes.map(
                      ({
                        tieCandidate,
                        transitionCandidate,
                        tieMusicXmlIncomingLimited,
                        tieMusicXmlOutgoingLimited,
                        ...tone
                      }) => {
                        if (tone.note !== note) return tone;
                        if (received && sameBend(tone.bend, expected)) matches += 1;
                        const { bend: _bend, ...written } = tone;
                        return written;
                      },
                    ),
                  },
            ),
          })),
        })),
      })),
    }));
  return (
    (expected === undefined || isBend(expected)) &&
    JSON.stringify(parts(before, false)) === JSON.stringify(parts(after, true)) &&
    matches === 1
  );
}
