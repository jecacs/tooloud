// Checks real clicks and keys where the signs of the score stand close together.
//
//   cd apps/desktop
//   npm run tauri build -- --no-bundle
//   src-tauri/linux/headless.sh node src-tauri/linux/click-check.mjs
import assert from "node:assert/strict";
import { look, openApp } from "./webview.mjs";

const caretOf = async (app) => (await look(app)).caret;

/** The centers of painted texts, such as fret numbers, from left to right. */
const painted = (app, pattern, baseline = "") =>
  app.page(
    (pattern, baseline) =>
      [...document.querySelectorAll(".drawing text")]
        .filter((text) => new RegExp(`^${pattern}$`).test(text.textContent))
        .filter((text) => baseline === "" || text.style.dominantBaseline === baseline)
        .map((text) => {
          const { x, y } = text.getStartPositionOfChar(0).matrixTransform(text.getScreenCTM());
          return { text: text.textContent, x: x + text.getBoundingClientRect().width / 2, y };
        })
        .sort((one, other) => one.x - other.x),
    pattern,
    baseline,
  );
const fretsOf = (app) => painted(app, "[0-9]+", "middle");

/** The middle of the caret, and how far the sheet is scrolled and drawn. */
const marksOf = (app) =>
  app.page(() => {
    const { x, y, width, height } = document.querySelector(".caret").getBoundingClientRect();
    const [sheet, host] = [document.querySelector(".sheet"), document.querySelector(".drawing")];
    return {
      x: x + width / 2,
      y: y + height / 2,
      scrolled: sheet.scrollLeft,
      room: host.clientWidth,
      drawn: host.firstElementChild.getBoundingClientRect().width,
    };
  });

/** Fills bar 1 at 200% with sixteen 32nds at fret 12, each followed by an empty 32nd. */
async function fillDensely(app) {
  await app.type("-", "-", "-", "Ctrl+=", "Ctrl+=", "Ctrl+=");
  await app.type(...Array.from({ length: 15 }, () => ["1", "2", "Right", "Right"]).flat(), "1", "2");
  const { drawn, room } = await marksOf(app);
  assert.ok(drawn > room, "the dense bar should be wider than the window");
}

async function check(what, work) {
  const app = await openApp();
  try {
    await work(app);
  } finally {
    await app.end();
  }
  console.log(`ok  ${what}`);
}

await check("an empty 32nd between two notes takes a click and a note of its own", async (app) => {
  await fillDensely(app);
  await app.type("Home", "Right");
  const gap = "Bar 1, beat 1 1/8, string 1: empty";
  const { x, y } = await marksOf(app);
  await app.click(x, y);
  assert.equal(await caretOf(app), gap);
  await app.type("7");
  assert.match(await caretOf(app), /^Bar 1, beat 1 1\/8, string 1: B5, sounds B4, string 1 fret 7,/);
  const texts = async () => (await fretsOf(app)).map(({ text }) => text).join(" ");
  assert.match(await texts(), /^12 7( 12){15}$/);
  await app.type("Ctrl+Z");
  assert.equal(await caretOf(app), gap);
  assert.match(await texts(), /^12( 12){15}$/);
  await app.type("Ctrl+Y");
  assert.match(await texts(), /^12 7( 12){15}$/);
});

await check("two numbers on one string are picked and changed one at a time", async (app) => {
  await app.type("0", "Down", "0", "Up", "Alt+Down");
  const pick = async (fret) => {
    await app.type("Right");
    const number = (await fretsOf(app)).find(({ text }) => text === fret);
    await app.click(number.x, number.y);
    return caretOf(app);
  };
  assert.match(await pick("5"), /string 2: E5, sounds E4, string 2 fret 5,/);
  assert.match(await pick("0"), /string 2: B4, sounds B3, string 2 fret 0,/);
  await app.type("7");
  assert.match(await caretOf(app), /string 2: F♯5, sounds F♯4, string 2 fret 7,/);
  assert.match(await pick("5"), /string 2: E5, sounds E4, string 2 fret 5,/);
  await app.type("Ctrl+Z");
  assert.match(await pick("0"), /string 2: B4, sounds B3, string 2 fret 0,/);
  const finding = await app.page(() => document.querySelector(".finding").textContent);
  assert.equal(finding, "One string cannot sound two notes at once.");
});

await check("a click between two numbers stays on their string beside a number of the next one", async (app) => {
  // Frets 12 and 7 share string 2. The open string 3 lies under the gap between them.
  await app.type("7", "Down", "7", "Down", "0", "Up", "Up", "Alt+Down");
  const pick = async (x, y) => {
    await app.type("Right");
    await app.click(x, y);
    return caretOf(app);
  };
  let tried = 0;
  for (const zoom of ["100 %", "125 %", "160 %", "200 %"]) {
    if (zoom !== "100 %") await app.type("Ctrl+=");
    const size = () => app.page(() => document.querySelector("[aria-label='Size of the score']").textContent);
    assert.equal(await size(), zoom);
    const frets = await fretsOf(app);
    const row = frets[0].y;
    const chord = async () => (await fretsOf(app)).map(({ text, y }) => `${Math.abs(y - row) < 1 ? 2 : 3}/${text}`);
    const before = ["2/12", "3/0", "2/7"];
    assert.deepEqual(await chord(), before);

    // The mark in the TAB shows how far a number reaches.
    const boxes = [];
    for (const { x, y } of frets) {
      await pick(x, y);
      const marks = await app.page(() =>
        [...document.querySelectorAll(".selection")].map((mark) => mark.getBoundingClientRect().toJSON()),
      );
      boxes.push(marks.sort((one, other) => one.top - other.top).at(-1));
    }
    const [twelve, zero, seven] = boxes;
    // Real clicks land on whole points. This one lies beside the 0, before the 7 and on the side of string 2.
    const [x, y] = [Math.floor(zero.right) + 1, Math.floor(zero.top) + 1];
    const middle = (twelve.top + twelve.bottom + zero.top + zero.bottom) / 4;
    if (x >= seven.left || y >= middle) {
      console.log(`    not tried at ${zoom}: no whole point there`, JSON.stringify({ twelve, seven, zero }));
      continue;
    }
    tried += 1;
    assert.match(await pick(frets[1].x, frets[1].y), /string 3: G4, sounds G3, string 3 fret 0,/);
    assert.match(await pick(twelve.right + 2, row), /string 2: B5, sounds B4, string 2 fret 12,/);
    assert.match(await pick(x, y), /string 2: F♯5, sounds F♯4, string 2 fret 7,/, `the click at ${zoom}`);
    const after = ["2/12", "3/0", "2/9"];
    for (const [key, expected] of [
      ["9", after],
      ["Ctrl+Z", before],
      ["Ctrl+Y", after],
      ["Ctrl+Z", before],
    ]) {
      await app.type(key);
      assert.deepEqual(await chord(), expected, `${key} at ${zoom}`);
    }
  }
  assert.ok(tried > 0, "no zoom has a whole point there");
});

await check("the height of a D7 belongs to its own staff", async (app) => {
  await app.type("Ctrl+End", "2", "2");
  const head = (await painted(app, "[\uE0A2-\uE0A4]"))[0];
  await app.type("Right");
  const { x } = await marksOf(app);
  await app.click(x, head.y);
  assert.equal(await caretOf(app), "Bar 8, beat 2, at D7: empty");
  await app.type("Enter");
  assert.match(await caretOf(app), /^Bar 8, beat 2, at D7: D7, sounds D6, string 1 fret 22,/);
  await app.type("Ctrl+Z");
  assert.equal((await fretsOf(app)).length, 1);
  await app.type("Ctrl+Y");
  assert.equal((await fretsOf(app)).length, 2);
});

await check("a refused fret in a bar that fits moves nothing sideways", async (app) => {
  await fillDensely(app);
  // Some of these bars end at the edge of the window.
  for (let bar = 2; bar <= 8; bar += 1) {
    await app.type("Ctrl+Right", "End");
    const place = `Bar ${bar}, beat 4 7/8, string 1: empty`;
    const { scrolled } = await marksOf(app);
    for (const [keys, message] of [
      [[], null],
      [["2", "3"], "There is no fret 23. The highest fret is 22."],
      [["Escape"], null],
    ]) {
      await app.type(...keys);
      const seen = await look(app);
      assert.deepEqual([seen.caret, seen.message ?? null], [place, message]);
      const marks = await marksOf(app);
      assert.ok(Math.abs(marks.scrolled - scrolled) <= 1, `${place} moved from ${scrolled} to ${marks.scrolled}`);
    }
  }
});
