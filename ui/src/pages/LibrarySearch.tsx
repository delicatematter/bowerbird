// Library search: what a search of the Titles a Tuner save judges anew found, and Apply, which downloads it.
import { Fragment, useEffect, useState } from "react";
import { ActionList } from "../action-list";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { Bar, ErrorBox, Loading, useAction } from "../common";
import { actOnSearch, sayCanceled, searchActive, useLibrarySearch } from "../library-search";
import { useNow } from "../live";
import { say } from "../notice";
import { PageHead } from "../page-head";
import { ReleaseTable, type ReleaseRowView } from "../release-table";
import { Link, navigate, redirect } from "../router";
import { TableRow } from "../table-row";
import { useNames } from "../tracker-names";
import { TUNER_PATH } from "../tuner";
import type { FoundRelease, LibrarySearchGetOutput, RankedRelease } from "../types";
import { STATES } from "../states";
import { LIBRARY_SEARCH_WORDS, RELEASE_ROW_LABEL, countOf, dotJoined, reasonWords, sizeLabel, timeLeftLabel, waitingUntilLabel } from "../words";
import { DOWNLOADS_PATH } from "./Downloads";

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
  const apply = () =>
    void action.run(
      () => actOnSearch("apply"),
      ({ started }) => {
        if (started > 0) say({ word: LIBRARY_SEARCH_WORDS.applied, name: countOf(started, "download"), to: DOWNLOADS_PATH });
        leave();
      },
    );
  const cancel = () => void action.run(() => actOnSearch("cancel"), () => (sayCanceled(search), leave()));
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
              {!done && waits && found.length > 0 ? `Apply ${found.length} found` : done && found.length === 0 ? "Done" : "Apply"}
            </ButtonPrimary>
            <ButtonSecondary disabled={action.pending} onClick={cancel}>
              Cancel
            </ButtonSecondary>
          </>
        }
      />
      {action.error && <ErrorBox error={action.error} />}
      <div className="search-progress">
        <Bar held={titles > 0 ? searched / titles : 1} fetching={0} />
        <span>
          {searched - missed} of {countOf(titles, "Title")} searched
        </span>
        <span className="tone-info">
          {dotJoined([
            `${countOf(replacements, "replacement")} found`,
            added > 0 && `${countOf(added, "missing file")} found`,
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
              lines: not_searched.map(({ title_id, title, reason }) => ({ key: title_id, name: title, detail: reason })),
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
    tracker: release.indexer_id == null ? "" : names.tracker(release.indexer_id),
    sizeText: release.bytes != null && sizeLabel(release.bytes),
    seeders: held ? null : release.seeders,
    score: release.score.total,
    state: held ? RELEASE_ROW_LABEL.held : RELEASE_ROW_LABEL.best,
    current: held,
    recommended: !held,
    out: false,
    fewSeeders: false,
  });
  return (
    <table className="found-table">
      <thead>
        <TableRow rowStyle="head">
          <th>Title</th>
          <th>Reason</th>
          <th className="num">Size</th>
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
              <TableRow rowStyle="plain" onClick={toggle}>
                <td>{dotJoined([one.title, one.parts])}</td>
                <td>
                  <span className="tone-info">{one.reason ? reasonWords(one.reason) : STATES.missing.word}</span>
                </td>
                <td className="num">
                  {held?.bytes != null && <span className="tone-info">{sizeLabel(held.bytes)} → </span>}
                  {release.bytes != null && sizeLabel(release.bytes)}
                </td>
                <td className="num">
                  {held && <span className="tone-info">{held.score.total} → </span>}
                  {release.score.total}
                </td>
                <td>
                  <button
                    type="button"
                    className="found-open"
                    aria-label={`Releases of ${one.title}`}
                    aria-expanded={open === key}
                    onClick={(event) => {
                      event.stopPropagation();
                      toggle();
                    }}
                  >
                    <span className="task-chevron" aria-hidden="true" />
                  </button>
                </td>
              </TableRow>
              {open === key && (
                <TableRow rowStyle="more">
                  <td colSpan={5}>
                    <ReleaseTable quality={false} score rows={[...(held ? [side(held, true)] : []), side(release, false)]} />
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
