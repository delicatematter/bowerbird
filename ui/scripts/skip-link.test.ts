// pnpm test
// #2446: the skip link draws nothing until a keyboard reaches it. A full-page capture of a scrolled page draws what is
// above the window, where the moved-up link sat in plain sight.
// Mutation: `opacity: 0` dropped from `a.skip-link`: the first assertion fails.
import assert from "node:assert/strict";
import { test } from "node:test";
import { measure, noChrome } from "./chrome-frame.ts";

const PAGE = `<a href="#main" class="button skip-link">Skip to content</a><main id="main" tabindex="-1" style="height: 3000px"></main>`;

test("the skip link is transparent until focused, then shown at the top", { skip: noChrome }, async () => {
  const seen = await measure<{ hidden: string; shown: string; top: number }>(
    PAGE,
    1440,
    `(() => {
      scrollTo(0, 600);
      const link = document.querySelector("a.skip-link");
      const hidden = getComputedStyle(link).opacity;
      link.focus();
      return { hidden, shown: getComputedStyle(link).opacity, top: link.getBoundingClientRect().top };
    })()`,
    { whole: true },
  );
  assert.equal(seen.hidden, "0", "unfocused, it draws nothing");
  assert.deepEqual([seen.shown, seen.top], ["1", 8], "focused, it shows at the top of the window");
});
