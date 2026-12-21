// Paints the color tokens of style.css's theme block from the palette `pages.palette` names.
import PALETTES from "./palettes.json";
import type { PagesSettings } from "./types";

export type PaletteName = PagesSettings["palette"];

export const PALETTE_NAMES = PALETTES.map((palette) => palette.name as PaletteName);

/** The last palette painted in this browser, so a reload paints it before settings_get answers. */
const LAST = "bowerbird.palette";

export function paint(name: string | null | undefined) {
  const palette = PALETTES.find((entry) => entry.name === name) ?? PALETTES[0];
  const root = document.documentElement.style;
  for (const [token, value] of Object.entries(palette.tokens)) root.setProperty(`--${token}`, value);
  localStorage.setItem(LAST, palette.name);
}

export const lastPainted = (): PaletteName => (localStorage.getItem(LAST) as PaletteName | null) ?? PALETTE_NAMES[0];

export const paintLast = () => paint(lastPainted());
