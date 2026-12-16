// The Scope picker, shared by adding a Want and changing one on the show page.
import { chosenAs, chosenStart, cleared, episodeToggled, inScope, numbered, seasonOn } from "./scope-adding";
import { Switch } from "./switch";
import type { Part, PartNumber, Scope } from "./types";
import { PART_STATE_LABEL, countOf, episodeCode, episodeCount, pad, seasonLabel, specialsLast } from "./words";

/** `held`: in the Library; kept in the Scope, else its Part goes `skipped`. */
export type Episode = PartNumber & { name?: string | null; held?: boolean };

/** The Parts the picker lists: those with a season and number. */
export function episodesOf(parts: Pick<Part, "season" | "number" | "name">[], held: PartNumber[] = []): Episode[] {
  return parts.flatMap(({ season, number, name }) =>
    season != null && number != null
      ? [{ season, number, name, held: held.some((p) => p.season === season && p.number === number) }]
      : [],
  );
}

type Season = { season: number; episodes: Episode[] };

function bySeason(episodes: Episode[]): Season[] {
  const seasons = new Map<number, Episode[]>();
  for (const episode of episodes) {
    seasons.set(episode.season, [...(seasons.get(episode.season) ?? []), episode]);
  }
  return specialsLast(
    [...seasons]
      .sort(([a], [b]) => a - b)
      .map(([season, list]) => ({ season, episodes: list.sort((a, b) => a.number - b.number) })),
  );
}

export function ScopePicker(props: {
  episodes: Episode[];
  scope: Scope;
  onChange: (scope: Scope) => void;
}) {
  const { episodes, scope, onChange } = props;
  const seasons = bySeason(episodes);
  const chosen = scope.selection === "all" ? undefined : scope.selection;

  const choose = (seasonNumbers: number[], parts: PartNumber[]) => onChange(chosenAs(scope, seasonNumbers, parts));

  const toggleSeason = (season: Season, on: boolean) => {
    if (!chosen) return;
    const rest = chosen.seasons.filter((s) => s !== season.season);
    // A whole season replaces its single episodes; unticking it leaves only the held ones.
    const parts = chosen.parts.filter((p) => p.season !== season.season);
    if (on) choose([...rest, season.season].sort((a, b) => a - b), parts);
    else choose(rest, [...parts, ...season.episodes.filter((e) => e.held).map(numbered)]);
  };

  const toggleEpisode = (season: Season, episode: Episode, on: boolean) => {
    if (chosen) onChange(episodeToggled(scope, episode, on, season.episodes));
  };

  const empty = !!chosen && chosen.seasons.length === 0 && !episodes.some((e) => !e.held && inScope(scope, e));

  return (
    <div className="scope">
      {seasons.length > 0 && (
        <div className="segmented" role="group" aria-label="Which episodes">
          <button
            type="button"
            className={chosen ? undefined : "on"}
            onClick={() => onChange({ ...scope, selection: "all" })}
          >
            Every episode
          </button>
          <button type="button" className={chosen ? "on" : undefined} onClick={() => chosen || onChange(chosenStart(scope, episodes))}>
            Choose seasons or episodes
          </button>
        </div>
      )}
      {seasons.length === 0 && (
        <p className="muted">Not matched yet: every episode</p>
      )}
      {chosen && (
        <>
          <button type="button" className="link" disabled={empty} onClick={() => onChange(cleared(scope, episodes))}>
            Clear
          </button>
          <ul className="scope-seasons">
            {seasons.map((season) => {
              const whole = chosen.seasons.includes(season.season);
              const open = season.episodes.filter((e) => !e.held);
              const held = season.episodes.length - open.length;
              const picked = open.filter((e) => inScope(scope, e)).length;
              if (!whole && open.length === 0) {
                return (
                  <li key={season.season}>
                    <span className="check held">
                      <span className="pill">{PART_STATE_LABEL.available}</span>
                      <span>
                        {seasonLabel(season.season)} <span className="muted">{countOf(held, "episode")}</span>
                      </span>
                    </span>
                  </li>
                );
              }
              return (
                <li key={season.season}>
                  <label className="check">
                    <Switch
                      on={seasonOn(scope, season.season, season.episodes)}
                      label={seasonLabel(season.season)}
                      onChange={(on) => toggleSeason(season, on)}
                    />
                    <span>
                      {seasonLabel(season.season)}{" "}
                      <span className="muted">
                        {whole
                          ? `all ${season.episodes.length} episodes, and any added later`
                          : picked
                            ? `${picked} of ${countOf(open.length, "episode")}`
                            : countOf(open.length, "episode")}
                        {!whole && held > 0 && ` · ${held} ${PART_STATE_LABEL.available.toLowerCase()}`}
                      </span>
                    </span>
                  </label>
                  {open.length > 0 && (
                    <details open={!whole && picked > 0 && picked < open.length}>
                      <summary>Episodes</summary>
                      <ul className="scope-episodes">
                        {season.episodes.map((episode) => (
                          <li key={episode.number}>
                            {episode.held ? (
                              <span className="check held">
                                <span className="pill">{PART_STATE_LABEL.available}</span>
                                <EpisodeName episode={episode} />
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
            })}
          </ul>
        </>
      )}
      <label className="check future">
        <Switch on={scope.future} label="New episodes" onChange={(future) => onChange({ ...scope, future })} />
        <span>New episodes</span>
      </label>
    </div>
  );
}

function EpisodeName({ episode }: { episode: Episode }) {
  return (
    <span>
      <code>{episodeCode(episode.season, episode.number) || pad(episode.number)}</code> {episode.name}
    </span>
  );
}

/** What saving does: for a new Want counted here, for an existing one from `want_rescope`'s plan. */
export function ScopePreview(props: {
  wanted: { season: number | null }[];
  skipped: { season: number | null }[];
  existing?: boolean;
  /** A new Want's `future`: with nothing wanted now, it still waits for new episodes. */
  future?: boolean;
}) {
  const { wanted, skipped, existing, future } = props;
  if (existing) {
    if (wanted.length === 0 && skipped.length === 0) return <p className="preview muted">No change</p>;
    const moves = [
      wanted.length > 0 && `wants ${episodeCount(wanted)} more`,
      skipped.length > 0 && `stops wanting ${episodeCount(skipped)}`,
    ];
    return (
      <p className="preview">
        Saving {moves.filter(Boolean).join(" and ")}
        {skipped.length > 0 && <span className="muted"> Files already in the library stay.</span>}
      </p>
    );
  }
  if (wanted.length === 0) return <p className="preview">{future ? "New episodes only" : "Nothing"}</p>;
  return (
    <p className="preview">
      {episodeCount(wanted)} wanted{skipped.length > 0 && `, ${episodeCount(skipped)} not`}
    </p>
  );
}
