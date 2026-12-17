// The browser's title (#2198). A page's name lives in its one `h1`; the title follows it, then the h1's `data-page`
// or else the lit header section, so Settings > Library and the Library, or a Title and its Want, read apart.

const BRAND = "Bowerbird";

/** The heading's words, without a help mark inside it. */
function headingOf(heading: Element | null): string {
  if (!heading) return "";
  const copy = heading.cloneNode(true) as Element;
  for (const mark of copy.querySelectorAll("button")) mark.remove();
  return (copy.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** `Name · Section · Bowerbird`, each part once. */
function pageTitle(): string {
  const heading = document.querySelector("h1");
  const lit = document.querySelector('.site-header nav [aria-current="page"]');
  // The link's own words, before a count such as Warnings' badge.
  const section = lit?.firstChild?.textContent?.trim() ?? "";
  const parts = [headingOf(heading), heading?.getAttribute("data-page") ?? section, BRAND].filter((part) => part !== "");
  return [...new Set(parts)].join(" · ");
}

/** Keeps `document.title` on the page shown; returns its stop. */
export function followPageName(): () => void {
  const update = () => {
    const title = pageTitle();
    if (document.title !== title) document.title = title;
  };
  const watch = new MutationObserver(update);
  watch.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["aria-current"] });
  update();
  return () => watch.disconnect();
}
