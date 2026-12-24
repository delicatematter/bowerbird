// Covers the whole window while the way into the Library is made ready behind it: after a switch
// to Active, which restarts Bowerbird, and at the end of setup. BEHAVIORS 5.13, 8.12.
import { useEffect, useState } from "react";
import { navigate } from "./router";

/** How long the words stand once the window is black, at the least. */
const HOLD_MS = 2000;

type Shown = { words: string; leaving: boolean };

let show: (now: Shown | undefined) => void = () => undefined;
let blackNow = () => {};
let drawn = false;
let drawnNow = () => {};

/** Opens the Library behind `words`, once `ready` ends. Its refusal takes the cover away and is thrown on. */
export async function openLibraryBehind(words: string, ready?: Promise<unknown>) {
  const black = new Promise<void>((resolve) => (blackNow = resolve));
  show({ words, leaving: false });
  try {
    const held = black.then(() => new Promise((done) => setTimeout(done, HOLD_MS)));
    await Promise.all([black, ready]);
    navigate("/");
    // A page that saw the new mode first may have opened it already.
    const library = drawn ? undefined : new Promise<void>((resolve) => (drawnNow = resolve));
    await Promise.all([held, library]);
  } finally {
    show({ words, leaving: true });
  }
}

/** The Library says when its Titles are drawn, or its error. */
export function useLibraryDrawn(now: boolean) {
  useEffect(() => {
    if (!now) return;
    drawn = true;
    drawnNow();
    return () => {
      drawn = false;
    };
  }, [now]);
}

/** Mounted once, outside the Shell, which draws nothing but Loading at times. Each fade's end moves it on, so no motion rule may take the fade away. */
export function Blackout() {
  const [now, setNow] = useState<Shown>();
  useEffect(() => {
    show = setNow;
    return () => {
      show = () => undefined;
    };
  }, []);
  if (!now) return null;
  return (
    <div className={now.leaving ? "blackout leaving" : "blackout"} role="status" onAnimationEnd={() => (now.leaving ? setNow(undefined) : blackNow())}>
      <span className="type-h1">{now.words}</span>
    </div>
  );
}
