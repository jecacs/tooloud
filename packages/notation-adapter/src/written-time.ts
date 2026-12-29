import type { Exact, NoteBase, WrittenValue } from "./contract.ts";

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

export function exactPositiveLength(value: unknown): Fraction | undefined {
  if (typeof value !== "string" || !EXACT_ONSET.test(value)) return;
  const [numerator, denominator] = fraction(value);
  if (numerator === 0n || numerator > 9223372036854775807n || denominator > 18446744073709551615n) return;
  if (denominator === 1n && value.includes("/")) return;
  let a = numerator;
  let b = denominator;
  while (b !== 0n) [a, b] = [b, a % b];
  if (a === 1n) return [numerator, denominator];
}

export function checkedWrittenEnd(onset: unknown, value: WrittenValue): Fraction | undefined {
  if (typeof onset !== "string" || !EXACT_ONSET.test(onset) || !value) return;
  const { base, dots, tuplet } = value;
  if (
    !BASES.includes(base) ||
    !Number.isInteger(dots) ||
    dots < 0 ||
    dots > 4 ||
    (tuplet !== null &&
      (!tuplet ||
        !Number.isInteger(tuplet.actual) ||
        tuplet.actual < 1 ||
        tuplet.actual > 65535 ||
        !Number.isInteger(tuplet.normal) ||
        tuplet.normal < 1 ||
        tuplet.normal > 65535 ||
        tuplet.actual === tuplet.normal))
  )
    return;
  return writtenEnd(fraction(onset), value);
}
