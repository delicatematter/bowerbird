// A sign that an action worked and outlives the page (#1909, #1881): a word, and the Title it
// touched as a link. It lives in the app's frame, so one said before a page change shows on the next page.
import { useEffect, useState } from "react";
import { Link } from "./router";
import { nameAndYear } from "./words";

export type Said = { word: string; title: { id: string; name: string; year?: number | null } };

type Shown = Said & { at: number };

let count = 0;
const listeners = new Set<(now: Shown | undefined) => void>();

const show = (now: Shown | undefined) => {
  for (const listener of listeners) listener(now);
};

/** Replaces the notice showing. */
export function say(said: Said) {
  show({ ...said, at: ++count });
}

/** Mounted once; it fades out by CSS and goes when the fade ends. */
export function Notice() {
  const [now, setNow] = useState<Shown>();
  useEffect(() => {
    listeners.add(setNow);
    return () => {
      listeners.delete(setNow);
    };
  }, []);
  if (!now) return null;
  // A new key restarts the fade.
  return (
    <p key={now.at} className="notice action-notice" role="status" onAnimationEnd={() => show(undefined)}>
      {now.word} <Link to={`/titles/${now.title.id}`}>{nameAndYear(now.title.name, now.title.year)}</Link>
    </p>
  );
}
