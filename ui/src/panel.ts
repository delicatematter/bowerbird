// A panel opened by a button gives focus back to it on close, as `Modal` does for a dialog (#2322).
import { useEffect, useRef, useState } from "react";

const nameOf = (element: Element) => element.getAttribute("aria-label") ?? element.textContent;

/**
 * Put the returned ref on the panel's root. Focus goes back only if it was lost with the panel, never taken from where
 * a person moved it. A panel drawn in place of its opener gives focus to the button of the same name drawn back.
 */
export function useFocusBack<T extends HTMLElement>() {
  const panel = useRef<T>(null);
  // Read while rendering: by the effect, a field in the panel may have taken focus.
  const [opener] = useState(() => document.activeElement);
  useEffect(() => {
    const around = panel.current?.parentElement;
    const node = panel.current;
    return () => {
      // The effect's cleanup runs once the panel is out of the page, so focus that was in it is on the body by now.
      // A panel still in the page is StrictMode's rehearsed cleanup, not a close.
      if (node?.isConnected || document.activeElement !== document.body || !(opener instanceof HTMLElement)) return;
      const back = opener.isConnected
        ? opener
        : [...(around?.querySelectorAll("button") ?? [])].find((button) => button.isConnected && nameOf(button) === nameOf(opener));
      back?.focus();
    };
  }, [opener]);
  return panel;
}
