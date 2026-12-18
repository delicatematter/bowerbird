// The header's search bar stands only once the session has loaded. A `/` and the letters after it that come sooner
// wait here and go in the box when it is drawn (#2617).

/** How long after `/` a key still belongs to the search. */
const WINDOW_MS = 3000;

let slash: number | undefined;
let text = "";
let drawn = false;

/** A key here is typed into something, never the search's `/`. */
export const typingIn = (target: EventTarget | null) =>
  (target as HTMLElement | null)?.closest?.("input, textarea, select, [contenteditable], [role=dialog]") != null;

window.addEventListener("keydown", (event) => {
  if (drawn || event.metaKey || event.ctrlKey || event.altKey) return;
  const typing = typingIn(event.target);
  if (slash === undefined || typing || event.timeStamp - slash > WINDOW_MS) {
    slash = event.key === "/" && !typing ? event.timeStamp : undefined;
    text = "";
    if (slash !== undefined) event.preventDefault();
    return;
  }
  if (event.key.length === 1) text += event.key;
  else if (event.key === "Backspace") text = text.slice(0, -1);
  else if (event.key === "Escape") slash = undefined;
  else return;
  event.preventDefault();
});

/** What was typed after a `/` before the bar was drawn, if a `/` was; the bar is drawn from here on. */
export function searchDrawn(): string | undefined {
  drawn = true;
  const early = slash === undefined ? undefined : text;
  slash = undefined;
  return early;
}

/** The bar is gone: a `/` typed now waits for the next one. */
export function searchGone() {
  drawn = false;
}
