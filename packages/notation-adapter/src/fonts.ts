/// <reference types="vite/client" />
import bravura from "@coderline/alphatab/font/Bravura.woff2?url";

/** The family name that the drawings ask for. */
export const MUSIC_FONT = "Bravura";

/**
 * Loads the music font from the installed package.
 *
 * Await it before the first layout is shown. Without the font the drawing has
 * the right geometry but empty boxes instead of clefs, heads and rests. Fret
 * numbers use the local Arial or a font of the same widths, which needs no
 * loading. alphaTab measures each text font once and keeps the result, so a web
 * font for numbers would have to be ready here too.
 */
export async function loadNotationFonts(): Promise<void> {
  const font = new FontFace(MUSIC_FONT, `url(${JSON.stringify(bravura)}) format("woff2")`);
  document.fonts.add(await font.load());
}
