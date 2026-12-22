// The Scope picker of the Add dialog.
import { Help } from "./help";
import { Segment, Segmented } from "./segmented";
import { chosenAs, chosenStart, seasonToggled } from "./scope-adding";
import { Checkbox } from "./checkbox";
import { STATES } from "./states";
import type { Part, PartNumber, Scope, ShowStatus } from "./types";
import { countOf, dotJoined, episodeCount, newestFirst, seasonLabel } from "./words";

/** `held`: in the Library. */
export type Episode = PartNumber & { held?: boolean };

/** The Parts the picker lists: those with a season and number. */
export function episodesOf(parts: Pick<Part, "season" | "number">[], held: PartNumber[] = []): Episode[] {
  return parts.flatMap(({ season, number }) =>
    season != null && number != null ? [{ season, number, held: held.some((p) => p.season === season && p.number === number) }] : [],
  );
}

type Season = { season: number; episodes: number; held: number };

/** Nothing offers new episodes of an ended show (#1906). A saved `future` stays: a show that returns takes them (BEHAVIORS 1.6). */
export const offersNewEpisodes = (status: ShowStatus | null | undefined) => status !== "ended";

/** Newest first, as the Title page lists them. */
function bySeason(episodes: Episode[]): Season[] {
  const seasons = new Map<number, Season>();
  for (const { season, held } of episodes) {
    const row = seasons.get(season) ?? { season, episodes: 0, held: 0 };
    seasons.set(season, { season, episodes: row.episodes + 1, held: row.held + (held ? 1 : 0) });
  }
  return newestFirst([...seasons.values()]);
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

  return (
    <div className="scope">
      {seasons.length > 0 && (
        <div className="scope-head">
          <Segmented label="Which seasons">
            <Segment on={chosen === undefined} onClick={() => onChange({ ...scope, selection: "all" })}>
              Every episode
            </Segment>
            <Segment on={chosen !== undefined} onClick={() => chosen || onChange(chosenStart(scope, episodes))}>
              Choose seasons
            </Segment>
          </Segmented>
          {chosen && (
            <button type="button" disabled={chosen.seasons.length === 0} onClick={() => onChange(chosenAs(scope, []))}>
              Clear seasons
            </button>
          )}
        </div>
      )}
      {seasons.length === 0 && <p className="muted">Not matched yet: every episode</p>}
      {chosen && (
        <ul className="scope-seasons">
          {seasons.map((row) => {
            const on = chosen.seasons.includes(row.season);
            const label = seasonLabel(row.season);
            return (
              <li key={row.season}>
                <label className="check">
                  <Checkbox type="switch" on={on} label={label} onChange={(on) => onChange(seasonToggled(scope, row.season, on))} />
                  <span>
                    {label}{" "}
                    <span className="muted">
                      {dotJoined([countOf(row.episodes, "episode"), row.held > 0 && `${row.held} ${STATES.available.word.toLowerCase()}`])}
                    </span>
                    {on && (
                      <>
                        {" "}
                        <Help tip="search.whole_season" about={label} />
                      </>
                    )}
                  </span>
                </label>
              </li>
            );
          })}
        </ul>
      )}
      {offersNewEpisodes(status) && (
        <label className="check">
          <Checkbox type="switch" on={scope.future} label="New episodes" onChange={(future) => onChange({ ...scope, future })} />
          <span>New episodes</span>
        </label>
      )}
    </div>
  );
}

/** What adding wants: with nothing wanted now, a Want with `future` still waits for new episodes. */
export function ScopePreview(props: { wanted: { season: number | null }[]; skipped: { season: number | null }[]; future: boolean }) {
  const { wanted, skipped, future } = props;
  if (wanted.length === 0) return <p className="preview">{future ? "New episodes only" : "Nothing"}</p>;
  return (
    <p className="preview">
      {dotJoined([`${episodeCount(wanted)} wanted`, skipped.length > 0 && `${episodeCount(skipped)} ${STATES.skipped.word.toLowerCase()}`])}
    </p>
  );
}
