import { integer, isRecord } from "../playback/practice.ts";

export type ScoreExportFormat = "midi" | "musicXml";
export type ScoreExportFolder = "homeExports" | "previewExports";

export interface ScoreExportIdentity {
  readonly session: string;
  readonly revision: string;
  readonly operation: string;
  readonly format: ScoreExportFormat;
  readonly stem: string;
}

export interface ScoreExportIssue {
  readonly code: string;
  readonly count: number;
  readonly message: string;
  readonly part?: number;
  readonly bar?: number;
  readonly voice?: number;
}

export interface ScoreExportReview {
  readonly ticket: string;
  readonly folder: ScoreExportFolder;
  readonly fileName: string;
  readonly bytes: number;
  readonly sha256: string;
  readonly parts: number;
  readonly writtenBars: number;
  readonly performedBars: number;
  readonly issues: readonly ScoreExportIssue[];
}

export type ScoreExportAction =
  { readonly do: "review" | "cancel" | "check" } | { readonly do: "write"; readonly review: ScoreExportReview };

export interface ScoreExportCall extends ScoreExportIdentity {
  readonly action: ScoreExportAction;
}

export type ScoreExportResult = ScoreExportIdentity &
  (
    | { readonly kind: "ready"; readonly review: ScoreExportReview }
    | { readonly kind: "written"; readonly review: ScoreExportReview }
    | { readonly kind: "cancelled" }
    | { readonly kind: "blocked"; readonly issues: readonly ScoreExportIssue[]; readonly message: string }
    | { readonly kind: "failed" | "stale" | "unavailable" | "unknown"; readonly message: string }
  );

export interface ScoreExportScope {
  readonly folder: ScoreExportFolder;
  readonly parts: number;
  readonly writtenBars: number;
  readonly repeats: boolean;
  readonly voices: readonly (readonly number[])[];
}

const utf8 = new TextEncoder();
const alphanumeric = /^[\p{Alphabetic}\p{Number}]$/u;
const stemCharacter = /^[\p{Alphabetic}\p{Number} _-]$/u;
const issueCode = /^[a-z][A-Za-z0-9]{0,63}(?![\s\S])/u;
const identifier = /^[0-9a-f]{32}$/u;
const digest = /^[0-9a-f]{64}$/u;

export function validScoreExportStem(stem: unknown): stem is string {
  if (typeof stem !== "string" || stem.length < 1 || stem.length > 80 || utf8.encode(stem).length > 80) return false;
  const characters = Array.from(stem);
  return (
    alphanumeric.test(characters[0] ?? "") &&
    alphanumeric.test(characters.at(-1) ?? "") &&
    characters.every((char) => stemCharacter.test(char))
  );
}

export function scoreExportFileName(format: ScoreExportFormat, stem: string): string {
  return `${stem}.${format === "midi" ? "mid" : "musicxml"}`;
}

function exactKeys(value: Record<string, unknown>, required: readonly string[], optional: readonly string[] = []) {
  return (
    required.every((key) => Object.hasOwn(value, key)) &&
    Object.keys(value).every((key) => required.includes(key) || optional.includes(key))
  );
}

function plainMessage(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 256 &&
    !/[\p{Cc}\p{Zl}\p{Zp}]/u.test(value) &&
    utf8.encode(value).length <= 256
  );
}

function checkedIssues(input: unknown, scope: ScoreExportScope): readonly ScoreExportIssue[] | null {
  if (!Array.isArray(input) || input.length > 64) return null;
  const seen = new Set<string>();
  const issues: ScoreExportIssue[] = [];
  for (const issue of input) {
    if (!isRecord(issue) || !exactKeys(issue, ["code", "count", "message"], ["part", "bar", "voice"])) return null;
    const { code, count, message, part, bar, voice } = issue;
    if (
      typeof code !== "string" ||
      code.length > 64 ||
      !issueCode.test(code) ||
      seen.has(code) ||
      !integer(count, 1, 4_294_967_295) ||
      !plainMessage(message) ||
      (Object.hasOwn(issue, "part") && !integer(part, 1, Math.min(8, scope.parts))) ||
      (Object.hasOwn(issue, "bar") && !integer(bar, 1, Math.min(4096, scope.writtenBars))) ||
      (Object.hasOwn(issue, "voice") &&
        (typeof part !== "number" || !integer(voice, 1, 4) || !scope.voices[part - 1]?.includes(voice)))
    )
      return null;
    seen.add(code);
    issues.push(
      Object.freeze({
        code,
        count,
        message,
        ...(typeof part === "number" && { part }),
        ...(typeof bar === "number" && { bar }),
        ...(typeof voice === "number" && { voice }),
      }),
    );
  }
  return Object.freeze(issues);
}

function checkedReview(
  value: unknown,
  request: ScoreExportIdentity,
  scope: ScoreExportScope,
): ScoreExportReview | null {
  if (
    !isRecord(value) ||
    !exactKeys(value, [
      "ticket",
      "folder",
      "fileName",
      "bytes",
      "sha256",
      "parts",
      "writtenBars",
      "performedBars",
      "issues",
    ])
  )
    return null;
  const { ticket, folder, fileName, bytes, sha256, parts, writtenBars, performedBars } = value;
  if (
    typeof ticket !== "string" ||
    ticket.length !== 32 ||
    !identifier.test(ticket) ||
    folder !== scope.folder ||
    typeof fileName !== "string" ||
    fileName !== scoreExportFileName(request.format, request.stem) ||
    !integer(bytes, 1, 16 * 1024 * 1024) ||
    typeof sha256 !== "string" ||
    sha256.length !== 64 ||
    !digest.test(sha256) ||
    !integer(parts, 1, 8) ||
    parts !== scope.parts ||
    !integer(writtenBars, 1, 4096) ||
    writtenBars !== scope.writtenBars ||
    !integer(performedBars, writtenBars, scope.repeats ? 4096 : writtenBars)
  )
    return null;
  const issues = checkedIssues(value.issues, scope);
  if (!issues) return null;
  // Copy the verified fields in canonical order so equality covers every field of the echo.
  return Object.freeze({
    ticket,
    folder: scope.folder,
    fileName,
    bytes,
    sha256,
    parts,
    writtenBars,
    performedBars,
    issues,
  });
}

const responseIdentity = ["session", "revision", "operation", "format", "stem", "kind"] as const;

/** Verify the whole response against the issued call and its original score scope. */
export function checkedScoreExportResult(
  value: unknown,
  request: ScoreExportIdentity,
  scope: ScoreExportScope,
  approved: ScoreExportReview | undefined,
): ScoreExportResult | null {
  if (
    !isRecord(value) ||
    value.session !== request.session ||
    value.revision !== request.revision ||
    value.operation !== request.operation ||
    value.format !== request.format ||
    value.stem !== request.stem
  )
    return null;
  const { kind } = value;
  switch (kind) {
    case "ready":
    case "written": {
      if (!exactKeys(value, [...responseIdentity, "review"])) return null;
      const review = checkedReview(value.review, request, scope);
      if (!review) return null;
      if (approved ? JSON.stringify(approved) !== JSON.stringify(review) : kind === "written") return null;
      return { ...request, kind, review };
    }
    case "cancelled":
      return exactKeys(value, responseIdentity) ? { ...request, kind } : null;
    case "blocked": {
      if (!exactKeys(value, [...responseIdentity, "issues", "message"]) || !plainMessage(value.message)) return null;
      const issues = checkedIssues(value.issues, scope);
      return issues?.length ? { ...request, kind, issues, message: value.message } : null;
    }
    case "failed":
    case "stale":
    case "unavailable":
    case "unknown":
      return exactKeys(value, [...responseIdentity, "message"]) && plainMessage(value.message)
        ? { ...request, kind, message: value.message }
        : null;
    default:
      return null;
  }
}
