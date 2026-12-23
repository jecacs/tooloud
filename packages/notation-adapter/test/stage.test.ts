import { beforeEach, describe, expect, test } from "vitest";
import type { Layout, LayoutRequest, Renderer } from "../src/contract.ts";
import { Stage } from "../src/index.ts";
import { blank, guitar } from "./scores.ts";

/** A renderer that finishes a layout only when the test says so. */
class SlowRenderer implements Renderer {
  readonly asked: { request: LayoutRequest; finish(layout: Layout): void; fail(error: Error): void }[] = [];
  disposed = false;

  layout(request: LayoutRequest): Promise<Layout> {
    return new Promise((finish, fail) => this.asked.push({ request, finish, fail }));
  }

  dispose(): void {
    this.disposed = true;
  }

  finish(index: number, layout: Layout): void {
    this.asked[index]?.finish(layout);
  }

  fail(index: number, message: string): void {
    this.asked[index]?.fail(new Error(message));
  }
}

const request = (session: string, revision: string, width = 700): LayoutRequest => ({
  score: { ...guitar(blank()), session, revision },
  width,
  scale: 1,
});

/** A drawing that is recognized by one word. */
const picture = (word: string): Layout => ({
  width: 700,
  height: 200,
  pieces: [{ box: { x: 0, y: 12, width: 700, height: 180 }, svg: `<svg>${word}</svg>` }],
  geometry: { notes: [], cells: [], lines: [] },
});

describe("a stage", () => {
  let host: HTMLElement;
  let renderer: SlowRenderer;
  let stage: Stage;

  beforeEach(() => {
    host = { innerHTML: "" } as HTMLElement;
    renderer = new SlowRenderer();
    stage = new Stage(host, renderer);
  });

  /** The pixels and the geometry always belong to the same layout. */
  const expectOnPage = (layout: Layout) => {
    expect(host.innerHTML).toContain(layout.pieces[0]?.svg);
    expect(stage.shown?.layout).toBe(layout);
  };

  test("shows a layout together with its geometry", async () => {
    const asked = request("s1", "8");
    const showing = stage.show(asked);
    expect([host.innerHTML, stage.shown]).toEqual(["", null]);

    const layout = picture("eight");
    renderer.finish(0, layout);
    expect(await showing).toEqual({ score: asked.score, layout, generation: 1 });
    expect(await showing).toBe(stage.shown);
    expect(host.innerHTML).toBe(
      '<div style="position:relative;width:700px;height:200px">' +
        '<div style="position:absolute;left:0px;top:12px"><svg>eight</svg></div></div>',
    );
  });

  test("ignores the first layout of revision 8 when it ends after the second", async () => {
    const [narrow, wide] = [stage.show(request("s1", "8", 500)), stage.show(request("s1", "8", 900))];
    const [first, second] = [picture("narrow"), picture("wide")];
    renderer.finish(1, second);
    expect((await wide)?.generation).toBe(2);
    expectOnPage(second);
    renderer.finish(0, first);
    expect(await narrow).toBeNull();
    expectOnPage(second);
  });

  test("ignores the first layout also when it ends first", async () => {
    const [narrow, wide] = [stage.show(request("s1", "8", 500)), stage.show(request("s1", "8", 900))];
    renderer.finish(0, picture("narrow"));
    expect(await narrow).toBeNull();
    expect([host.innerHTML, stage.shown]).toEqual(["", null]);
    const second = picture("wide");
    renderer.finish(1, second);
    await wide;
    expectOnPage(second);
  });

  test("ignores revision 8 when it ends after revision 9", async () => {
    const [eight, nine] = [stage.show(request("s1", "8")), stage.show(request("s1", "9"))];
    const newer = picture("nine");
    renderer.finish(1, newer);
    await nine;
    renderer.finish(0, picture("eight"));
    expect(await eight).toBeNull();
    expectOnPage(newer);
  });

  test("refuses revision 8 when it is asked for after revision 9", async () => {
    const nine = stage.show(request("s1", "9"));
    expect(await stage.show(request("s1", "8"))).toBeNull();
    // The late request neither reached the renderer nor displaced the newer one.
    expect(renderer.asked).toHaveLength(1);
    const newer = picture("nine");
    renderer.finish(0, newer);
    await nine;
    expectOnPage(newer);
  });

  test.each([
    ["9", "10"],
    ["18446744073709551614", "18446744073709551615"],
  ])("knows that revision %s is older than %s", async (older, newer) => {
    const showing = stage.show(request("s1", newer));
    expect(await stage.show(request("s1", older))).toBeNull();
    renderer.finish(0, picture("newer"));
    expect(await showing).not.toBeNull();
  });

  test("keeps the closed session away after a reopen with the same revision", async () => {
    const closed = stage.show(request("s1", "8"));
    const reopened = stage.show(request("s2", "8"));
    const current = picture("reopened");
    renderer.finish(1, current);
    expect((await reopened)?.score.session).toBe("s2");
    renderer.finish(0, picture("closed"));
    expect(await closed).toBeNull();
    expectOnPage(current);
    // A late request of the closed session is not new, whatever its revision says.
    expect(await stage.show(request("s1", "9"))).toBeNull();
    expect(renderer.asked).toHaveLength(2);
    expectOnPage(current);
  });

  test("starts a reopened session at a lower revision", async () => {
    const before = stage.show(request("s1", "40"));
    renderer.finish(0, picture("closed"));
    await before;
    const reopened = stage.show(request("s2", "0"));
    const current = picture("reopened");
    renderer.finish(1, current);
    await reopened;
    expectOnPage(current);
  });

  test("shows nothing after it is disposed", async () => {
    const first = stage.show(request("s1", "8"));
    renderer.finish(0, picture("eight"));
    await first;
    const late = stage.show(request("s1", "9"));
    stage.dispose();
    expect(renderer.disposed).toBe(true);
    expect([host.innerHTML, stage.shown]).toEqual(["", null]);
    renderer.finish(1, picture("nine"));
    expect(await late).toBeNull();
    expect([host.innerHTML, stage.shown]).toEqual(["", null]);
    expect(await stage.show(request("s1", "10"))).toBeNull();
    expect(renderer.asked).toHaveLength(2);
  });

  test("keeps the last drawing when a layout fails", async () => {
    const good = picture("eight");
    const first = stage.show(request("s1", "8"));
    renderer.finish(0, good);
    await first;
    const second = stage.show(request("s1", "9"));
    renderer.fail(1, "no room");
    await expect(second).rejects.toThrow("no room");
    expectOnPage(good);
    // The next layout is not affected.
    const third = stage.show(request("s1", "10"));
    const next = picture("ten");
    renderer.finish(2, next);
    await third;
    expectOnPage(next);
  });

  test("does not report the failure of a layout that nobody waits for", async () => {
    const [old, current] = [stage.show(request("s1", "8")), stage.show(request("s1", "9"))];
    renderer.fail(0, "too late to matter");
    expect(await old).toBeNull();
    const newer = picture("nine");
    renderer.finish(1, newer);
    await current;
    expectOnPage(newer);
  });
});
