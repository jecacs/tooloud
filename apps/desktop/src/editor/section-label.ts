/** Mirrors the Rust policy so the editor can explain why a draft cannot be applied. */
export function sectionLabelError(label: string): string | null {
  if (!label) return "Enter a section label.";
  if (label.length > 64 || [...label].length > 32) return "Use at most 32 characters.";
  if (/^\p{White_Space}|\p{White_Space}$/u.test(label)) return "Remove leading or trailing whitespace.";
  if (/[\p{Cc}\p{Cs}\u2028-\u202e\u2066-\u2069]/u.test(label))
    return "Use a single line without control characters or text direction overrides.";
  return null;
}
