// The search of the Library a Tuner save offers: its state, its actions and its line on the Tuner.
import type { ReactNode } from "react";
import { call } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, useAction, useLoad, When } from "./common";
import { say } from "./notice";
import { navigate } from "./router";
import { TUNER_PATH } from "./tuner";
import type { LibrarySearchAction, LibrarySearchOutput, LibrarySearchGetOutput } from "./types";
import { LIBRARY_SEARCH_WORDS, countOf } from "./words";

export const LIBRARY_SEARCH_PATH = `${TUNER_PATH}/search`;

/** With `rows`, what it found and what it could not search too. */
export const useLibrarySearch = (rows: boolean) =>
  useLoad(
    `library_search_get:${rows}`,
    () => call<LibrarySearchGetOutput>("library_search_get", { rows }),
    (change) => change.kind === "nudge" && change.nudge.name === "task",
  );

/** While it runs or waits for Apply, no value it judges by can be saved. */
export const searchActive = (search: LibrarySearchGetOutput) => search.state === "searching" || search.state === "searched";

export const actOnSearch = (action: LibrarySearchAction) => call<LibrarySearchOutput>("library_search", { action });

/** Said once a Cancel worked: what the Trackers answered is not lost. */
export const sayCanceled = (search: LibrarySearchGetOutput) =>
  say({ word: LIBRARY_SEARCH_WORDS.canceled, answer: search.searched > 0 ? `${countOf(search.searched, "Title")} kept for 12 hrs` : undefined });

/** The Tuner's line under its head: a search offered, or the one that holds its values. */
export function LibrarySearchLine({ search }: { search: LibrarySearchGetOutput }) {
  const action = useAction();
  if (search.state === "none") return null;
  const cancel = () => void action.run(() => actOnSearch("cancel"), () => sayCanceled(search));
  const line = (lead: ReactNode, rest: string, buttons: ReactNode) => (
    <div className="panel library-search-line">
      <p>
        {lead} <span className="tone-info">· {rest}</span>
      </p>
      {buttons}
    </div>
  );
  const { titles, searched, replacements } = search;
  return (
    <>
      {search.state === "offered"
        ? line(
            <span title={search.changed.join(", ")}>
              {LIBRARY_SEARCH_WORDS.changed} {search.changed_at && <When at={search.changed_at} />}
            </span>,
            LIBRARY_SEARCH_WORDS.mayBeBetter(titles),
            <>
              <ButtonPrimary disabled={action.pending} onClick={() => void action.run(() => actOnSearch("start"), () => navigate(LIBRARY_SEARCH_PATH))}>
                {LIBRARY_SEARCH_WORDS.start}
              </ButtonPrimary>
              <ButtonSecondary disabled={action.pending} onClick={() => void action.run(() => actOnSearch("dismiss"))}>
                Dismiss
              </ButtonSecondary>
            </>,
          )
        : line(
            search.state === "searching" ? `${LIBRARY_SEARCH_WORDS.active} · ${searched} of ${titles}` : `${LIBRARY_SEARCH_WORDS.done} · ${countOf(replacements, "replacement")}`,
            search.state === "searching" ? LIBRARY_SEARCH_WORDS.holds : LIBRARY_SEARCH_WORDS.doneHolds,
            <>
              <ButtonSecondary onClick={() => navigate(LIBRARY_SEARCH_PATH)}>Open</ButtonSecondary>
              <ButtonSecondary disabled={action.pending} onClick={cancel}>
                {LIBRARY_SEARCH_WORDS.cancel}
              </ButtonSecondary>
            </>,
          )}
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
