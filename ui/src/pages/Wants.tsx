import { Segment, Segmented } from "../segmented";
import { Fragment } from "react";
import { call } from "../api";
import { AttemptFacts, DownloadBar, Empty, ErrorBox, Joined, Loading, NoMatches, WantLine, mediaPathPage, remember, remembered } from "../common";
import { type LiveMessage, wordChanged } from "../live";
import { Help } from "../help";
import { Choice, FilterBar, FilterChips, MoreOnScroll, TextFilter, usePagedList } from "../paged-list";
import { Link, redirect, useLocation } from "../router";
import { SearchButton } from "../search";
import { TitleCard } from "../title-card";
import { TrackerNames } from "../tracker-names";
import { STATES, WANT_STATES } from "../states";
import type {
  BestSeen,
  DownloadProgress,
  ListedWant,
  WantDetail,
  WantListOutput,
  WantSort,
  WantState,
} from "../types";
import { SORTS, TAB_OF, addressOf, filterOf, statesOf, type Shown } from "../wants-filter";
import { PageHead } from "../page-head";
import {
  countOf,
  countOfWhole,
  dotJoined,
  dateLabel,
  linesOutDate,
  pillClass,
  qualityLead,
  seasonLabel,
  sizeLabel,
} from "../words";

/** The queue: what is pending or on its way. A Want opens its own page; the Library is only what is held. */
const PAGE = 50;

/** The counts as `want_list` last served them, so they hold still while another filter loads. */
const COUNTS = "want_list:counts";

type Counts = Pick<WantListOutput, "by_state" | "open">;

export function Wants() {
  const { query } = useLocation();
  const filter = filterOf(query, WANT_STATES);
  const { name, shown, sort, missing } = filter;
  const list = usePagedList<ListedWant, WantListOutput>({
    key: `want_list:${name}:${shown}:${sort}:${missing}`,
    page: PAGE,
    read: (offset, limit): Promise<WantListOutput> => {
      const states = statesOf(shown, WANT_STATES);
      // Under a name, this read supplies only the tab counts, so a name never narrows them.
      const every: Promise<WantListOutput | undefined> =
        name && offset === 0 ? call<WantListOutput>("want_list", { states, limit: 1 }) : Promise.resolve(undefined);
      const page = call<WantListOutput>("want_list", { name: name || undefined, states, missing, sort, offset, limit });
      return Promise.all([page, every]).then(([listed, every]) => {
        const counted = name ? every : listed;
        if (counted) remember(COUNTS, { by_state: counted.by_state, open: counted.open });
        return listed;
      });
    },
    rereadOn: (change, wants) => rereadsWants(change, wants.flatMap((want) => want.summary.downloads)),
    idOf: (want) => want.id,
  });
  const counts = remembered<Counts>(COUNTS);
  const filtered = !!name || !!missing || shown !== "open";
  const show = (next: Shown) => redirect(addressOf({ ...filter, shown: next }));
  const clearTo = (next: typeof filter) => () => redirect(addressOf(next));
  // The state is shown by the counts, not a chip.
  const chips = [
    ...(name ? [{ key: "name", label: `“${name}”`, remove: clearTo({ ...filter, name: "" }) }] : []),
    ...(missing ? [{ key: "missing", label: STATES.missing.word, remove: clearTo({ ...filter, missing: false }) }] : []),
  ];
  const clearAll = clearTo({ name: "", shown: "open", sort });
  const wants = list.items ?? [];
  const total = list.total;
  // With no Want at all there is nothing to filter or sort (#2204).
  const none = !name && !!counts?.by_state.every((row) => row.wants === 0);

  return (
    <section>
      <PageHead
        title="Wants"
        summary={counts && total !== undefined && headCount(total, !!name || !!missing, tabOf(counts, none ? "all" : shown))}
        tabs={counts && !none && <StateCounts counts={counts} shown={shown} onShow={show} />}
      />
      {!none && (
        <FilterBar>
          <TextFilter label="Filter by name" value={name} onChange={(next) => redirect(addressOf({ ...filter, name: next }))} />
          <Choice label="Sort" value={sort} options={SORTS} onChange={(next: WantSort) => redirect(addressOf({ ...filter, sort: next }))} />
        </FilterBar>
      )}
      <FilterChips chips={chips} />
      {list.error && <ErrorBox error={list.error} />}
      {!list.error &&
        total === 0 &&
        !list.loading &&
        (filtered ? (
          <NoMatches clear={clearAll} />
        ) : (
          // #2468: closed Wants exist, so the Open tab alone is empty.
          <Empty title={none ? "No Wants" : "No open Wants"}>
            <SearchButton>Search films and shows</SearchButton>
          </Empty>
        ))}
      {wants.length > 0 && (
        <ul className="grid want-grid">
          {wants.map((want) => (
            <WantCard key={want.id} want={want} />
          ))}
        </ul>
      )}
      {list.loading && wants.length === 0 && <Loading />}
      {wants.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

function rereadsWants(change: LiveMessage, downloads: DownloadProgress[]): boolean {
  if (change.kind === "event") return change.event.name !== "feed_gap";
  if (change.kind !== "nudge") return false;
  if (change.nudge.name === "job") return true;
  // A shown Download's figures move by themselves; its new word moves the Want's state.
  return change.nudge.name === "download" && wordChanged(change.nudge.download, downloads);
}

type Tab = { value: Shown; label: string; wants: number; trouble?: boolean };

/** Open, as served (#2469), each state with its count, then All. */
function tabsOf({ by_state, open }: Counts): Tab[] {
  const states = new Map<WantState, Tab>();
  for (const row of by_state) {
    const state = TAB_OF[row.state] ?? row.state;
    const tab = states.get(state);
    if (tab) tab.wants += row.wants;
    else states.set(state, { value: state, label: STATES[state].word, wants: row.wants, trouble: STATES[state].tone === "trouble" });
  }
  return [
    { value: "open", label: "Open", wants: open },
    ...states.values(),
    { value: "all", label: "All", wants: by_state.reduce((total, row) => total + row.wants, 0) },
  ];
}

/** A state no Want is in has no row, so no tab: it counts 0. Open and All always have one, so the fallback is a state. */
function tabOf(counts: Counts, shown: Shown): Tab {
  return tabsOf(counts).find((tab) => tab.value === shown) ?? { value: shown, label: STATES[shown as WantState].word, wants: 0 };
}

/** The head's count (#2440). */
function headCount(listed: number, named: boolean, tab: Tab): string {
  const count = named ? countOfWhole(listed, tab.wants, "Want") : countOf(tab.wants, "Want");
  return tab.value === "all" ? count : dotJoined([count, tab.label]);
}

function StateCounts({ counts, shown, onShow }: { counts: Counts; shown: Shown; onShow: (shown: Shown) => void }) {
  const buttons = tabsOf(counts);
  return (
    <Segmented label="State" className="want-counts">
      {buttons.map((button) => (
        <Segment key={button.value} on={button.value === shown} count={button.wants} onClick={() => onShow(button.value)}>
          <span className={button.trouble ? "trouble" : undefined}>{button.label}</span>
        </Segment>
      ))}
    </Segmented>
  );
}

/** The Library's card, counting the Want's Scope; its facts under it, outside the card's link. */
function WantCard({ want }: { want: ListedWant }) {
  return (
    <TitleCard summary={want.summary} to={`/titles/${want.title.id}`} counted={want.progress}>
      <div className="card-facts">
        {want.summary.downloads.map((download) => (
          <DownloadBar key={download.client_download_id} download={download} stated bar={false} />
        ))}
        <WantLine want={want} />
        <WantFacts want={want} />
      </div>
    </TitleCard>
  );
}

/**
 * Each value beside its label, one line each, the labels one fixed column on every card: Profile, the reason it
 * wants better, the release date, the last and next search or match, and the best Release seen. Added is on the Want page.
 */
function WantFacts({ want }: { want: WantDetail }) {
  const readOnly = want.read_only_media_path;
  const reason = want.progress.wants_better_reason;
  // A line above that names the same date stands for it (#1907).
  const out = linesOutDate(want) && want.released === want.out_date ? null : want.released;
  return (
    <dl className="want-facts">
      {readOnly && (
        <>
          <dt>Media path</dt>
          <dd>
            <Link to={mediaPathPage(readOnly)}>{readOnly}</Link>
          </dd>
        </>
      )}
      <dt>Profile</dt>
      <dd>{want.title.profile_id}</dd>
      {reason && (
        <>
          <dt>Wants better</dt>
          <dd>
            {/* Breaks at its underscores only, so the mark never stands alone. */}
            <span className="nowrap">
              <code className="muted">
                {reason.split("_").map((word, at) => (
                  <Fragment key={word}>
                    {at > 0 && (
                      <>
                        _<wbr />
                      </>
                    )}
                    {word}
                  </Fragment>
                ))}
              </code>
              <Help tip={`wants_better.${reason}`} about={reason} />
            </span>
          </dd>
        </>
      )}
      {out && (
        <>
          <dt>Out</dt>
          <dd>{dateLabel(out)}</dd>
        </>
      )}
      <AttemptFacts want={want} />
      {want.best_seen.map((seen) => (
        <Fragment key={seen.season ?? "film"}>
          <dt>Best seen</dt>
          <dd>
            <BestSeenWords seen={seen} />
          </dd>
        </Fragment>
      ))}
    </dl>
  );
}

/** "WEB-DL 1080p · 7.1GB · North · Few seeders", the Release's name behind its quality. */
function BestSeenWords({ seen }: { seen: BestSeen }) {
  const size = seen.quality.size;
  return (
    <Joined
      parts={[
        ...(seen.season == null ? [] : [seasonLabel(seen.season)]),
        <span title={seen.release_name}>{qualityLead(seen.quality)}</span>,
        ...(size != null && size > 0 ? [sizeLabel(size)] : []),
        ...(seen.indexers.length > 0 ? [<TrackerNames ids={seen.indexers} />] : []),
        <span className={pillClass("trouble")}>{seen.why}</span>,
      ]}
    />
  );
}
