// pnpm test
// #2204: at every desktop width the header search shows its placeholder whole, and the header
// fits, Sign out included, even beside a long account name. Headless Chrome lays it out.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import type { ComponentType } from "react";
import { measure, noChrome } from "./chrome-frame.ts";
import { done, load, mount, type Answers } from "./page.ts";

after(done);

const { App } = await load<{ App: ComponentType }>("App.tsx");

const AT = "2026-12-14T10:00:00Z";

const answers = (displayName: string): Answers => ({
  "/auth/session": {
    oidc: null,
    setup: false,
    user: { added_at: AT, display_name: displayName, email: "wren@example.invalid", id: "user_1", password: true },
  },
  system_info: { hard_errors: [], mode: "live", started_at: AT },
  onboarding_get: { media_paths: 1, metadata: null, skipped: false, unfinished: false },
  want_list: { items: [], total: 0, next_offset: null, by_state: [], open: 0 },
  job_list: { items: [], total: 0, next_offset: null },
  warning_list: { items: [], total: 0, next_offset: null },
});

type Seen = { width: number; placeholder: number; room: number; signOut: number; nameCut: boolean; search: number; least: number; besideName: boolean; capped: boolean };

// The placeholder is measured in the input's own font: Chrome does not report a placeholder's overflow.
// An input's `clientWidth` is its text box's in Chrome, so the room is taken from its border box.
const HEADER = `(() => {
  const input = document.querySelector(".search input");
  const style = getComputedStyle(input);
  const pen = document.createElement("canvas").getContext("2d");
  pen.font = style.font;
  const buttons = [...document.querySelectorAll(".site-header button")];
  return {
    width: document.documentElement.scrollWidth,
    placeholder: pen.measureText(input.placeholder).width,
    room: input.getBoundingClientRect().width - ["paddingLeft", "paddingRight", "borderLeftWidth", "borderRightWidth"].reduce((sum, side) => sum + parseFloat(style[side]), 0),
    signOut: buttons.find((button) => button.textContent === "Sign out").getBoundingClientRect().right,
    nameCut: (() => { const a = document.querySelector(".site-header .account a"); return a.scrollWidth > a.clientWidth; })(),
    search: document.querySelector(".search").getBoundingClientRect().width,
    least: parseFloat(getComputedStyle(document.querySelector(".search")).minWidth),
    besideName: document.querySelector(".search").getBoundingClientRect().top < document.querySelector(".site-header .account").getBoundingClientRect().bottom,
    capped: (() => { const a = document.querySelector(".site-header .account a"); return a.getBoundingClientRect().width >= parseFloat(getComputedStyle(a).maxWidth) - 1; })(),
  };
})()`;

// Mutations: the `min-width: 901px and max-width: 75rem` block dropped: at 1024 the placeholder has
// 109 px of room. `.search { min-width: 16rem }` dropped: beside the long name at 1280 it is cut.
// `.account` back to `flex: none`: the long name pushes Sign out off the page. `.search` shrinking
// at 1 as the account does: the long name is cut beside a search wider than its least. A name cut at its own
// max-width, or beside a search on a row of its own, is not the search's doing.
const SHORT = "Wren";

for (const name of [SHORT, "Wilhelmina Ashcombe-Ravenscroft"]) {
  for (const width of [1024, 1199, 1201, 1280, 1440]) {
    test(`at ${width} px beside ${name} the search placeholder is whole and Sign out on the page`, { skip: noChrome }, async () => {
      await mount(App, "/wants", answers(name));
      const seen = await measure<Seen>(document.body.innerHTML, width, HEADER, { whole: true });
      assert.ok(seen.placeholder <= seen.room, `placeholder ${seen.placeholder} px in ${seen.room} px`);
      assert.ok(seen.width <= width, `${seen.width} px wide`);
      assert.ok(seen.signOut <= width, `Sign out ends at ${seen.signOut} px`);
      if (name === SHORT) assert.equal(seen.nameCut, false, "a short name is never cut");
      if (seen.nameCut && seen.besideName && !seen.capped) assert.ok(seen.search <= seen.least + 1, `the name is cut beside a search of ${seen.search} px`);
    });
  }
}
