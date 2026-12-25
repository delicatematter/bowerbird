// Reads the demo library: library.json, and the posters beside it.
import { readFileSync } from "node:fs";
import { join } from "node:path";

const read = (name) => JSON.parse(readFileSync(join(import.meta.dirname, name), "utf8"));
export const { media_paths: MEDIA_PATHS, titles: TITLES, episode_names: EPISODES } = read("library.json");

const slug = (name) => name.toLowerCase().normalize("NFKD").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
export const POSTERS = join(import.meta.dirname, "posters");
export const posterFile = ({ name }) => `${slug(name)}.webp`;
