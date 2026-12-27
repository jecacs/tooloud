interface TabIdentity {
  readonly id: string;
}

export function tabDestination(tabs: readonly TabIdentity[], from: string, key: string): string | undefined {
  const index = tabs.findIndex(({ id }) => id === from);
  if (index < 0) return undefined;
  switch (key) {
    case "ArrowLeft":
      return tabs[(index + tabs.length - 1) % tabs.length]?.id;
    case "ArrowRight":
      return tabs[(index + 1) % tabs.length]?.id;
    case "Home":
      return tabs[0]?.id;
    case "End":
      return tabs.at(-1)?.id;
    default:
      return undefined;
  }
}

/** An absent destination is an invalid or unchanged move. Null is a move to the end. */
export function tabMoveBefore(
  tabs: readonly TabIdentity[],
  from: string,
  before: string | null,
): string | null | undefined {
  const current = tabs.findIndex(({ id }) => id === from);
  const target = before === null ? tabs.length : tabs.findIndex(({ id }) => id === before);
  if (current < 0 || target < 0 || target === current || target === current + 1) return undefined;
  return before;
}

export function tabScrollOffset(current: number, width: number, total: number, direction: -1 | 1): number {
  const limit = Math.max(total - width, 0);
  return Math.min(limit, Math.max(0, current + direction * width * 0.8));
}
