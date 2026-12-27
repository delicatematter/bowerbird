// A Settings key never wraps, so a group's key column is its widest key and marks.
import { useEffect, type RefObject } from "react";

/** Sets `--key-col` on `root` to the widest `.field-key` under it, the second of a `.field-pair` left out, for `.field`'s first column. */
export function useKeyColumn(root: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const box = root.current;
    if (!box) return;
    const fit = () => {
      const widest = Math.max(0, ...[...box.querySelectorAll(".field-key:not(.field-pair > .field + .field *)")].map((key) => key.getBoundingClientRect().width));
      if (widest > 0) box.style.setProperty("--key-col", `${Math.ceil(widest)}px`);
      else box.style.removeProperty("--key-col");
    };
    fit();
    const watch = new MutationObserver(fit);
    watch.observe(box, { childList: true, subtree: true });
    // Crossing the phone width changes a key's width with no mutation.
    window.addEventListener("resize", fit);
    // The mono font arrives after the first layout.
    void document.fonts?.ready.then(fit);
    return () => {
      watch.disconnect();
      window.removeEventListener("resize", fit);
    };
  }, [root]);
}
