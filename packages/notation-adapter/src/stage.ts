import type { Layout, LayoutRequest, Name, Renderer, ScoreWindow } from "./contract.ts";

/** The drawing that is on the page, with the geometry that belongs to it. */
export interface Shown {
  readonly score: ScoreWindow;
  readonly layout: Layout;
  /** Counts the requests of this stage. */
  readonly generation: number;
}

/**
 * Puts drawings on the page and keeps old ones off it.
 *
 * Layouts may finish in any order. Only the newest request may appear. A
 * session that made way for another one never comes back, and within a session
 * a revision never makes way for an earlier one.
 */
export class Stage {
  readonly #host: HTMLElement;
  readonly #renderer: Renderer;
  readonly #left = new Set<Name>();
  #newest: ScoreWindow | null = null;
  #generation = 0;
  #shown: Shown | null = null;
  #disposed = false;

  constructor(host: HTMLElement, renderer: Renderer) {
    this.#host = host;
    this.#renderer = renderer;
  }

  get shown(): Shown | null {
    return this.#shown;
  }

  /**
   * Lays out a score and shows it. Returns null, and changes nothing, when a
   * newer request came in the meantime. A failed layout keeps the last drawing
   * and rejects.
   */
  async show(request: LayoutRequest): Promise<Shown | null> {
    const { score } = request;
    if (this.#disposed || this.#isOld(score)) return null;
    if (this.#newest && this.#newest.session !== score.session) this.#left.add(this.#newest.session);
    this.#newest = score;
    this.#generation += 1;
    const generation = this.#generation;
    const isCurrent = () => !this.#disposed && generation === this.#generation;

    let layout: Layout;
    try {
      layout = await this.#renderer.layout(request);
    } catch (error) {
      if (isCurrent()) throw error;
      return null;
    }
    if (!isCurrent()) return null;
    // One assignment replaces the picture, and nothing runs before the
    // geometry follows it.
    this.#host.innerHTML = pageOf(layout);
    this.#shown = { score, layout, generation };
    return this.#shown;
  }

  /** Empties the page. A layout that is still under way will not appear. */
  dispose(): void {
    if (this.#disposed) return;
    this.#disposed = true;
    this.#shown = null;
    this.#host.innerHTML = "";
    this.#renderer.dispose();
  }

  #isOld({ session, revision }: ScoreWindow): boolean {
    if (this.#left.has(session)) return true;
    const newest = this.#newest;
    return newest?.session === session && BigInt(revision) < BigInt(newest.revision);
  }
}

/** The pieces hold only markup that the renderer wrote itself. */
function pageOf({ width, height, pieces }: Layout): string {
  const drawn = pieces.map(
    ({ box, svg }) => `<div style="position:absolute;left:${box.x}px;top:${box.y}px">${svg}</div>`,
  );
  return `<div style="position:relative;width:${width}px;height:${height}px">${drawn.join("")}</div>`;
}
