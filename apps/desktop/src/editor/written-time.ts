import type { Exact, NoteBase, WrittenValue } from "@too-loud/notation-adapter";

/** The input durations, from long to short. */
export const BASES = [
  "whole",
  "half",
  "quarter",
  "eighth",
  "sixteenth",
  "thirtySecond",
  "sixtyFourth",
  "hundredTwentyEighth",
] as const satisfies readonly NoteBase[];

export const EXACT_ONSET = /^(0|[1-9]\d{0,18})(\/[1-9]\d{0,19})?$/;
export type Fraction = readonly [numerator: bigint, denominator: bigint];

export function fraction(exact: Exact): Fraction {
  const [numerator = "0", denominator = "1"] = exact.split("/");
  return [BigInt(numerator), BigInt(denominator)];
}

export const compare = ([a, b]: Fraction, [c, d]: Fraction): bigint => a * d - c * b;

/** The written value expresses a length in quarters. This is used only to check a page. */
export function writtenLength({ base, dots, tuplet }: WrittenValue): Fraction {
  const dotted = (1n << BigInt(dots + 1)) - 1n;
  const unit = 1n << BigInt(BASES.indexOf(base) + dots);
  return [4n * dotted * BigInt(tuplet?.normal ?? 1), unit * BigInt(tuplet?.actual ?? 1)];
}

export function writtenEnd([at, unit]: Fraction, value: WrittenValue): Fraction {
  const [length, denominator] = writtenLength(value);
  return [at * denominator + length * unit, unit * denominator];
}
