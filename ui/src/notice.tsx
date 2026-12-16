// A sign that an action worked and outlives the page (#1909, #1881): a word, and what it touched, linked where
// it has a page. It lives in the app's frame, so one said before a page change shows on the next page.
import { useEffect, useState } from "react";
import { Link } from "./router";
import { DONE_LABEL, nameAndYear } from "./words";

/** What an action touched: its name, and its page when it has one. */
export type NoticeTarget = { name?: string; to?: string };

/** `answer`: what a Test or Check answered, after what it touched. */
export type Said = NoticeTarget & { word: string; answer?: string };

/** What a save names once it worked; false when it did not, which says nothing. */
export type Saved = NoticeTarget | false;

/** What a Save button reads. */
export type Submit = keyof typeof DONE_LABEL;

export const titleNamed = (title: { id: string; name: string; year?: number | null }): NoticeTarget => ({
  name: nameAndYear(title.name, title.year),
  to: `/titles/${title.id}`,
});

/** Added names the Want it made, by its Title's name. */
export const wantNamed = (want: { id: string; title: { name: string; year?: number | null } }): NoticeTarget => ({
  name: nameAndYear(want.title.name, want.title.year),
  to: `/wants/${want.id}`,
});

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

/** Waits for a save, then says Saved or Added with what it names. */
export async function sayDone(submit: Submit, saving: Promise<Saved>): Promise<Saved> {
  // A rejected save says nothing, as a refused one does.
  let saved: Saved;
  try {
    saved = await saving;
  } catch {
    saved = false;
  }
  if (saved) say({ word: DONE_LABEL[submit], ...saved });
  return saved;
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
      {now.word}
      {now.name && " "}
      {now.name && (now.to ? <Link to={now.to}>{now.name}</Link> : now.name)}
      {now.answer && ` · ${now.answer}`}
    </p>
  );
}
