// The Scope picker, shared by adding a Want and changing one on the show page.
import { Help } from "./help";
import { Segment, Segmented } from "./segmented";
import { chosenStart, cleared, episodeToggled, inScope, seasonOn, seasonToggled } from "./scope-adding";
import { Switch } from "./switch";
import type { Part, PartNumber, Scope, ShowStatus } from "./types";
import { PART_STATE_LABEL, countOf, dotJoined, episodeCode, episodeCount, episodeName, newestFirst, pad, partDateLabel, seasonLabel, seasonsLabel } from "./words";

/** `held`: in the Library; it joins the Scope only when ticked. `out` and `out_date`: as the server says (`part::is_out`, `part::out_day`). */
export type Episode = PartNumber & { name?: string | null; held?: boolean; air?: string | null; out?: boolean; out_date?: string | null };

/** The Parts the picker lists: those with a season and number. */
export function episodesOf(
  parts: (Pick<Part, "season" | "number" | "name"> & { release_dates?: Part["release_dates"]; out?: boolean; out_date?: string | null })[],
  held: PartNumber[] = [],
): Episode[] {
  return parts.flatMap(({ season, number, name, release_dates, out, out_date }) =>
    season != null && number != null
      ? [{ season, number, name, air: release_dates?.air, out, out_date, held: held.some((p) => p.season === season && p.number === number) }]
      : [],
  );
}

type Season = { season: number; episodes: Episode[] };

/** Nothing offers new episodes of an ended show (#1906). A saved `future` stays: a show that returns takes them (BEHAVIORS 1.6). */
export const offersNewEpisodes = (status: ShowStatus | null | undefined) => status !== "ended";

/** Newest first, as the Title page lists them. */
function bySeason(episodes: Episode[]): Season[] {
  const seasons = new Map<number, Episode[]>();
  for (const episode of episodes) {
    seasons.set(episode.season, [...(seasons.get(episode.season) ?? []), episode]);
  }
  return newestFirst([...seasons].map(([season, list]) => ({ season, episodes: list.sort((a, b) => a.number - b.number) })));
}

/**
 * The season the picker opens at, the newest with an episode out (else the newest), and the
 * seasons before it, folded into one row when there are two or more (#2029).
 */
function seasonsShown(seasons: Season[]): { opened?: number; folded: number[] } {
  const regular = seasons.filter((season) => season.season !== 0);
  const opened = (regular.find((season) => season.episodes.some((e) => e.out)) ?? regular[0])?.season;
  const older = opened === undefined ? [] : regular.filter((season) => season.season < opened).map((season) => season.season);
  return { opened, folded: older.length > 1 ? older : [] };
}

export function ScopePicker(props: {
  episodes: Episode[];
  scope: Scope;
  onChange: (scope: Scope) => void;
  /** The show's; required so no picker forgets `offersNewEpisodes`. */
  status: ShowStatus | null | undefined;
}) {
  const { episodes, scope, onChange, status } = props;
  const seasons = bySeason(episodes);
  const chosen = scope.selection === "all" ? undefined : scope.selection;

  const toggleSeason = (season: Season, on: boolean) => onChange(seasonToggled(scope, season.season, on, season.episodes));

  const toggleEpisode = (season: Season, episode: Episode, on: boolean) => {
    if (chosen) onChange(episodeToggled(scope, episode, on, season.episodes));
  };

  const empty = !!chosen && chosen.seasons.length === 0 && !episodes.some((e) => !e.held && inScope(scope, e));
  const { opened, folded } = seasonsShown(seasons);
  const notHeld = (season: Season) => season.episodes.filter((e) => !e.held);
  const picked = (season: Season) => notHeld(season).filter((e) => inScope(scope, e)).length;
  // Some but not all of a season picked: what was asked for stays in view.
  const partly = (season: Season) => !chosen?.seasons.includes(season.season) && picked(season) > 0 && picked(season) < notHeld(season).length;

  const row = (season: Season) => {
    if (!chosen) return null;
    const whole = chosen.seasons.includes(season.season);
    const open = notHeld(season);
    const held = season.episodes.length - open.length;
    if (!whole && open.length === 0) {
      return (
        <li key={season.season}>
          <span className="check held">
            <span className="switch-room" />
            <span>
              {seasonLabel(season.season)} <span className="muted">{countOf(held, "episode")}</span>
            </span>
            <span className="pill">{PART_STATE_LABEL.available}</span>
          </span>
        </li>
      );
    }
    return (
      <li key={season.season}>
        <label className="check">
          <Switch on={seasonOn(scope, season.season, season.episodes)} label={seasonLabel(season.season)} onChange={(on) => toggleSeason(season, on)} />
          <span>
            {seasonLabel(season.season)}{" "}
            <span className="muted">
              {whole
                ? `all ${season.episodes.length} episodes`
                : picked(season)
                  ? `${picked(season)} of ${countOf(open.length, "episode")}`
                  : countOf(open.length, "episode")}
              {!whole && held > 0 && ` · ${held} ${PART_STATE_LABEL.available.toLowerCase()}`}
            </span>
            {whole && (
              <>
                {" "}
                <Help tip="search.whole_season" about={seasonLabel(season.season)} />
              </>
            )}
          </span>
        </label>
        {open.length > 0 && (
          <details open={season.season === opened || partly(season)}>
            <summary>Episodes</summary>
            <ul className="scope-episodes">
              {season.episodes.map((episode) => (
                <li key={episode.number}>
                  {episode.held ? (
                    <span className="check held">
                      <span className="switch-room" />
                      <EpisodeName episode={episode} />
                      <span className="pill">{PART_STATE_LABEL.available}</span>
                    </span>
                  ) : (
                    <label className="check">
                      <Switch
                        on={inScope(scope, episode)}
                        label={episodeCode(episode.season, episode.number) || pad(episode.number)}
                        onChange={(on) => toggleEpisode(season, episode, on)}
                      />
                      <EpisodeName episode={episode} />
                    </label>
                  )}
                </li>
              ))}
            </ul>
          </details>
        )}
      </li>
    );
  };

  const inFold = seasons.filter((season) => folded.includes(season.season));
  const foldPicked = inFold.reduce((sum, season) => sum + picked(season), 0);
  const foldOpen = inFold.reduce((sum, season) => sum + notHeld(season).length, 0);
  const fold = (
    <li key="folded">
      <details className="folded" open={inFold.some(partly)}>
        <summary>
          {seasonsLabel(folded)}{" "}
          <span className="muted">{foldPicked ? `${foldPicked} of ${countOf(foldOpen, "episode")}` : countOf(foldOpen, "episode")}</span>
        </summary>
        <ul className="scope-seasons">{inFold.map(row)}</ul>
      </details>
    </li>
  );

  return (
    <div className="scope">
      {seasons.length > 0 && (
        <div className="scope-head">
          <Segmented label="Which episodes">
            <Segment on={chosen === undefined} onClick={() => onChange({ ...scope, selection: "all" })}>
              Every episode
            </Segment>
            <Segment on={chosen !== undefined} onClick={() => chosen || onChange(chosenStart(scope, episodes))}>
              Choose seasons or episodes
            </Segment>
          </Segmented>
          {chosen && (
            <button type="button" disabled={empty} onClick={() => onChange(cleared(scope))}>
              Clear episodes
            </button>
          )}
        </div>
      )}
      {seasons.length === 0 && (
        <p className="muted">Not matched yet: every episode</p>
      )}
      {chosen && (
        <>
          <ul className="scope-seasons">
            {seasons.map((season) => (folded.includes(season.season) ? season.season === folded[0] && fold : row(season)))}
          </ul>
        </>
      )}
      {offersNewEpisodes(status) && (
        <label className="check future">
          <Switch on={scope.future} label="New episodes" onChange={(future) => onChange({ ...scope, future })} />
          <span>New episodes</span>
        </label>
      )}
    </div>
  );
}

function EpisodeName({ episode }: { episode: Episode }) {
  const date = partDateLabel({ episode: true, out: !!episode.out, out_date: episode.out_date ?? null, air: episode.air });
  return (
    <span>
      <code>{episodeCode(episode.season, episode.number) || pad(episode.number)}</code> {episode.name && episodeName(episode.name)}
      {date && <span className="muted"> {date}</span>}
    </span>
  );
}

/** What saving does: for a new Want counted here, for an existing one from `want_rescope`'s plan. */
export function ScopePreview(props: {
  wanted: { season: number | null }[];
  skipped: { season: number | null }[];
  /** The plan's: whether saving changes the Want, New episodes as it would save them, and the Scope's label. */
  existing?: { changed: boolean; future: boolean; wasFuture: boolean; scope: string };
  /** A new Want's `future`: with nothing wanted now, it still waits for new episodes. */
  future?: boolean;
}) {
  const { wanted, skipped, existing, future } = props;
  if (existing) {
    if (!existing.changed) return <p className="preview muted">No change</p>;
    const moves = [
      wanted.length > 0 && `wants ${episodeCount(wanted)} more`,
      skipped.length > 0 && `stops wanting ${episodeCount(skipped)}`,
      existing.future !== existing.wasFuture && (existing.future ? "wants new episodes" : "stops wanting new episodes"),
    ].filter(Boolean);
    return (
      <p className="preview">
        Saving {moves.length > 0 ? moves.join(" and ") : `wants ${existing.scope}`}
        {skipped.length > 0 && <span className="muted"> Files already in the Library stay.</span>}
      </p>
    );
  }
  if (wanted.length === 0) return <p className="preview">{future ? "New episodes only" : "Nothing"}</p>;
  return (
    <p className="preview">
      {dotJoined([`${episodeCount(wanted)} wanted`, skipped.length > 0 && `${episodeCount(skipped)} ${PART_STATE_LABEL.skipped.toLowerCase()}`])}
    </p>
  );
}
