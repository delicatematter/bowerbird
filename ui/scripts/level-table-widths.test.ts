// pnpm test
// #2305: a Profile's Levels table fits its box at every width, each bar whole, with no sideways scroll.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType, type ReactNode } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import type { Field } from "../src/types.ts";
import { done, load, mount } from "./page.ts";

after(done);

const { ProfilePage } = await load<{ ProfilePage: ComponentType<{ id: string }> }>("pages/Profiles.tsx");
const { SettingsLayout } = await load<{ SettingsLayout: ComponentType<{ path: string; children: ReactNode }> }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, locked: null, restarts: null, expects: "text", ...more }) as Field;

const rate = (key: string) => field(key, "rate", { nullable: true, expects: "a size per hour, like 1.8GB/h" });
const LEVELS = field("levels", "list", {
  required: true,
  item: field("", "group", { fields: [field("resolution", "choice", { required: true, choices: ["2160p", "1080p", "720p", "sd", "any"] }), rate("min"), rate("max"), rate("target"), field("prefer_hdr", "switch")] }),
});
const ITEM = {
  levels: [
    { resolution: "2160p", min: "15GB/h", target: "28GB/h", max: "60GB/h" },
    { resolution: "1080p", min: "4GB/h", target: "11GB/h", max: "16GB/h" },
    { resolution: "1080p", min: "1.5GB/h", target: "2.5GB/h", max: "4GB/h" },
    { resolution: "720p", min: "700MB/h", target: "1.5GB/h", max: "2.5GB/h" },
    { resolution: "sd" },
  ],
};

type Seen = { width: number; scrolls: boolean; wide: boolean; cut: number[]; apart: string[] };

const WIDTHS = [390, 768, 1024, 1440, 2560];

/**
 * At each width: whether the Levels box scrolls sideways, whether its table is wider than the box or the window, the
 * rows whose bar is cut or under 120 px, and the header keys not over their inputs. One frame resized, as a Chrome
 * start per width outlasts the test's time limit.
 */
const SEEN = `${JSON.stringify(WIDTHS)}.map((width) => {
  frameElement.style.width = width + "px";
  frameElement.getBoundingClientRect();
  const box = document.querySelector(".level-table");
  const edge = box.getBoundingClientRect();
  const table = box.querySelector("table").getBoundingClientRect();
  const cut = [...box.querySelectorAll(".level-track")]
    .map((track, row) => [row + 1, track.getBoundingClientRect()])
    .filter(([, bar]) => bar.left < edge.left - 0.5 || bar.right > edge.right + 0.5 || bar.width < 120)
    .map(([row]) => row);
  const first = box.querySelectorAll("tbody tr")[0].children;
  const apart = [...box.querySelectorAll("thead th code")]
    .filter((key, column) => key.offsetParent && Math.abs(key.closest("th").getBoundingClientRect().left - first[column].getBoundingClientRect().left) > 0.5)
    .map((key) => key.textContent);
  return {
    width: innerWidth,
    scrolls: box.scrollWidth > box.clientWidth,
    wide: table.width > edge.width + 0.5 || table.right > innerWidth + 0.5,
    cut,
    apart,
  };
})`;

// Mutations: no `stack` on the table: it scrolls at 390. The container query never matching: it scrolls at 1024.
// The last track `auto`, not the remove button's 30px: the keys sit apart from their inputs at 1024.
test("a Profile's Levels table fits its box and shows each bar whole at every width", { skip: noChrome }, async () => {
  await mount(
    () => createElement(SettingsLayout, { path: "/settings/profiles/made-up" }, createElement(ProfilePage, { id: "made-up" })),
    "/settings/profiles/made-up",
    {
      profile_list: { profiles: [], titles: {} },
      config_schema: { fields: { profile: [LEVELS] } },
      config_list: { kinds: [{ kind: "profile", folder: "profiles", items: [{ id: "made-up", errors: [], item: ITEM }] }] },
    },
  );
  const seen = await measure<Seen[]>(document.body.innerHTML, 2560, SEEN);
  assert.deepEqual(
    seen,
    WIDTHS.map((width) => ({ width, scrolls: false, wide: false, cut: [], apart: [] })),
  );
});
