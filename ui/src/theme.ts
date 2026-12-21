// Paints the color tokens of style.css's theme block from the theme `appearance.theme` names.
import THEMES from "./themes.json";
import type { AppearanceSettings } from "./types";

export type ThemeName = AppearanceSettings["theme"];

export const THEME_NAMES = THEMES.map((theme) => theme.name as ThemeName);

/** The last theme painted in this browser, so a reload paints it before settings_get answers. */
const LAST = "bowerbird.theme";

export function paint(name: string | null | undefined) {
  const theme = THEMES.find((entry) => entry.name === name) ?? THEMES[0];
  const root = document.documentElement.style;
  for (const [token, value] of Object.entries(theme.tokens)) root.setProperty(`--${token}`, value);
  localStorage.setItem(LAST, theme.name);
}

export const lastPainted = (): ThemeName => (localStorage.getItem(LAST) as ThemeName | null) ?? THEME_NAMES[0];

export const paintLast = () => paint(lastPainted());
