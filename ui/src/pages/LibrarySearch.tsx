// Library search: what a search of the Titles a Tuner save judges anew found, and Apply, which downloads it.
import { Fragment, useEffect, useState } from "react";
import { ActionList } from "../action-list";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ErrorBox, Loading, useAction } from "../common";
import { joinedText, quoted } from "../free-text";
import { actOnSearch, searchActive, useLibrarySearch } from "../library-search";
import { useNow } from "../live";
import { PageHead } from "../page-head";
import { Progress } from "../progress";
import { ReleaseTable, type ReleaseRowView } from "../release-table";
import { Link, navigate, redirect } from "../router";
import { TableRow } from "../table-row";
import { useNames } from "../tracker-names";
import { TUNER_PATH } from "../tuner";
import type { FoundRelease, LibrarySearchGetOutput, RankedRelease } from "../types";
import { STATES } from "../states";
import { LIBRARY_SEARCH_WORDS, NEW_FILES, RELEASE_ROW_LABEL, YOUR_FILES, capitalized, countOf, dotJoined, failedWords, reasonWords, sizeLabel, timeLeftLabel, waitingUntilLabel } from "../words";

export function LibrarySearch() {
  const loaded = useLibrarySearch(true);
  const idle = loaded.status === "ready" && !searchActive(loaded.value);
  useEffect(() => {
    if (idle) redirect(TUNER_PATH);
  }, [idle]);
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  if (loaded.status !== "ready" || idle) return <Loading />;
  return <Searched search={loaded.value} />;
}

function Searched({ search }: { search: LibrarySearchGetOutput }) {
  const action = useAction();
  const names = useNames();
  const now = useNow();
  const { state, titles, searched, replacements, added, bytes, waits, found, not_searched } = search;
  const done = state === "searched";
  const leave = () => navigate(TUNER_PATH);
  const apply = () => void action.run(() => actOnSearch("apply"), leave);
  const cancel = () => void action.run(() => actOnSearch("cancel"), leave);
  const missed = titles > 0 ? not_searched.length : 0;
  const left = done || waits ? undefined : timeLeftLabel(search.started_at, searched, titles, now);
  return (
    <section>
      <p className="form-page-back">
        <Link to={TUNER_PATH}>← Tuner</Link>
      </p>
      <PageHead
        title={LIBRARY_SEARCH_WORDS.title}
        actions={
          <>
            {/* While a Tracker's limit holds the rest back, what is found can be taken; the Titles left out keep their files. */}
            <ButtonPrimary disabled={action.pending || !(done || (waits && found.length > 0))} onClick={apply}>
              {!done && waits && found.length > 0 ? `Apply ${countOf(new Set(found.map((one) => one.title_id)).size, "title")}` : done && found.length === 0 ? "Done" : "Apply"}
            </ButtonPrimary>
            <ButtonSecondary disabled={action.pending} onClick={cancel}>
              Cancel
            </ButtonSecondary>
          </>
        }
      />
      {action.error && <ErrorBox error={action.error} />}
      <div className="search-progress">
        <Progress value={titles > 0 ? searched : 1} total={titles || 1} />
        <span>
          {searched - missed} of {countOf(titles, "title")} searched
        </span>
        <span className="tone-info">
          {dotJoined([
            `Replacements for ${countOf(replacements, "title")}`,
            added > 0 && `missing files for ${countOf(added, "title")}`,
            left,
            (done || waits) && bytes > 0 && `${sizeLabel(bytes)} to download`,
          ])}
        </span>
      </div>
      {!done && waits && (
        <p className="search-wait">
          <span className="tone-attention">{waitingUntilLabel(waits.until, now)}</span>{" "}
          <span className="tone-info">{LIBRARY_SEARCH_WORDS.waitsFor(search.waits_for.map(names.tracker), waits.why)}</span>
        </p>
      )}
      {found.length > 0 && <FoundTable found={found} />}
      {not_searched.length > 0 && (
        <ActionList
          groups={[
            {
              key: "not_searched",
              head: LIBRARY_SEARCH_WORDS.notSearched,
              figures: [String(not_searched.length)],
              open: done,
              lines: not_searched.map(({ title_id, title, reason, terms }) => ({ key: title_id, name: <Link to={`/titles/${title_id}`}>{title}</Link>, detail: failedWords(terms, names.tracker) || reason })),
            },
          ]}
        />
      )}
    </section>
  );
}

const keyOf = ({ title_id, release }: FoundRelease) => `${title_id} ${release.name}`;

function FoundTable({ found }: { found: FoundRelease[] }) {
  const [open, setOpen] = useState<string>();
  const names = useNames();
  const side = (release: RankedRelease, held: boolean): ReleaseRowView => ({
    name: release.name,
    tracker: release.tracker_id == null ? "" : names.tracker(release.tracker_id),
    sizeText: release.bytes != null && sizeLabel(release.bytes),
    seeders: held ? null : release.seeders,
    score: release.score.total,
    state: held ? RELEASE_ROW_LABEL.held : RELEASE_ROW_LABEL.best,
    held,
    recommended: !held,
    out: false,
    fewSeeders: false,
  });
  return (
    <table className="found-table stack">
      <thead>
        <TableRow rowStyle="head">
          <th>Title</th>
          <th>Reason</th>
          <th className="num">{YOUR_FILES}</th>
          <th className="num">{NEW_FILES}</th>
          <th className="num">Score</th>
          <th aria-label="Releases" />
        </TableRow>
      </thead>
      <tbody>
        {found.map((one) => {
          const key = keyOf(one);
          const { held, release } = one;
          const toggle = () => setOpen((now) => (now === key ? undefined : key));
          return (
            <Fragment key={key}>
              <TableRow rowStyle="plain" opens>
                <td>{joinedText([one.title, one.parts ?? ""], " · ")}</td>
                <td>
                  <span className="tone-info">{one.reason ? capitalized(reasonWords(one.reason)) : STATES.missing.word}</span>
                </td>
                <td className="num tone-info" data-label={YOUR_FILES}>{held?.bytes != null && sizeLabel(held.bytes)}</td>
                <td className="num" data-label={NEW_FILES}>{release.bytes != null && sizeLabel(release.bytes)}</td>
                <td className="num" data-label="Score">
                  {held && <span className="tone-info">{held.score.total} → </span>}
                  {release.score.total}
                </td>
                <td>
                  <button
                    type="button"
                    className="found-open"
                    aria-label={quoted(joinedText(["Releases of", one.title], " "))}
                    aria-expanded={open === key}
                    onClick={toggle}
                  >
                    <span className="task-chevron" aria-hidden="true" />
                  </button>
                </td>
              </TableRow>
              {open === key && (
                <TableRow rowStyle="more">
                  <td colSpan={6}>
                    <ReleaseTable stack quality={false} score rows={[...(held ? [side(held, true)] : []), side(release, false)]} />
                  </td>
                </TableRow>
              )}
            </Fragment>
          );
        })}
      </tbody>
    </table>
  );
}
