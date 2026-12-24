// A sign that an action worked and outlives the page: a word, and what it touched, linked where
// it has a page. It lives in the app's frame, so one said before a page change shows on the next page.
import { useEffect, useState } from "react";
import { Link } from "./router";
import type { WantSearchOutput } from "./types";
import { ATTEMPT_OUTCOME_LABEL, DONE_LABEL, WANTED_LABEL, episodesLabel, nameAndYear } from "./words";

/** What an action touched: its name, and its page when it has one. */
export type NoticeTarget = { name?: string; to?: string };

/** `answer`: shown after what it touched, such as a Test's answer or what a Skip left unset. */
export type Said = NoticeTarget & { word: string; answer?: string };

/** What a save names once it worked; false when it did not, which says nothing. */
export type Saved = (NoticeTarget & { answer?: string; /** Kept by the page, not saved yet: says nothing. */ kept?: boolean }) | false;

/** What a Save button reads. */
export type Submit = keyof typeof DONE_LABEL;

export const titleNamed = (title: { id: string; name: string; year?: number | null }): NoticeTarget => ({
  name: nameAndYear(title.name, title.year),
  to: `/titles/${title.id}`,
});

/** Added names the Title of the Want it made. */
export const wantNamed = (want: { title: Titled }): NoticeTarget => titleNamed(want.title);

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
  if (saved && !saved.kept) say({ word: DONE_LABEL[submit], ...saved });
  return saved;
}

export type Titled = { id: string; name: string; year?: number | null };

/** A Take: Taken, then the episodes it widened the Want by. */
export function sayTaken(title: Titled, { widened }: Pick<WantSearchOutput, "widened">) {
  const answer = widened.length > 0 ? `${WANTED_LABEL} ${episodesLabel(widened)}` : undefined;
  say({ word: ATTEMPT_OUTCOME_LABEL.taken, ...titleNamed(title), answer });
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
