// The Scope picker, shared by adding a Want and changing one on the show page.
import type { Part, PartGroup, PartNumber, Scope } from "./types";
import { PART_STATE_LABEL, countOf, episodeCode, pad, seasonLabel, specialsLast } from "./words";

/** `held`: in the Library; kept in the Scope, else its Part goes `skipped`. */
export type Episode = PartNumber & { name?: string | null; held?: boolean };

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

/**
 * Whether a known episode is in the Scope's Selection; `future` only reaches later ones. The
 * server's `Scope::includes` for a Part known now, specials rule included.
 */
export function inScope(scope: Scope, episode: PartNumber): boolean {
  const selection = scope.selection;
  if (selection === "all") return !!scope.specials || episode.season !== 0;
  return (
    selection.seasons.includes(episode.season) ||
    selection.parts.some((p) => p.season === episode.season && p.number === episode.number)
  );
}

/** Episodes not held, by whether the Scope wants them. */
export function scopeCounts(scope: Scope, episodes: Episode[]): { wanted: number; skipped: number } {
  const open = episodes.filter((episode) => !episode.held);
  const wanted = open.filter((episode) => inScope(scope, episode)).length;
  return { wanted, skipped: open.length - wanted };
}

/**
 * The Scope that adds `target` (a season, or one episode of it) to a show's Parts not
 * skipped. want_add replaces the Scope and skips every Part outside it, files or not, so
 * what is held or wanted must be named too. A season goes whole, which takes its later
 * episodes, only when it was whole before or is the target.
 */
export function scopeAdding(seasons: PartGroup[], target: { season: number; number?: number }, base: Scope): Scope {
  const takes = (part: Part) =>
    part.state !== "skipped" ||
    (part.season === target.season && (target.number === undefined || part.number === target.number));
  const wasWhole = (season: number) =>
    base.selection === "all" ? season !== 0 || !!base.specials : base.selection.seasons.includes(season);
  const whole: number[] = [];
  const chosen: PartNumber[] = [];
  for (const { season, parts } of seasons) {
    if (season == null) continue;
    const taken = parts.filter(takes);
    const asked = wasWhole(season) || (season === target.season && target.number === undefined);
    if (asked && taken.length === parts.length) whole.push(season);
    else for (const part of taken) if (part.number != null) chosen.push({ season, number: part.number });
  }
  return { ...base, selection: { seasons: whole, parts: chosen } };
}

export function ScopePicker(props: {
  episodes: Episode[];
  scope: Scope;
  onChange: (scope: Scope) => void;
}) {
  const { episodes, scope, onChange } = props;
  const seasons = bySeason(episodes);
  const chosen = scope.selection === "all" ? undefined : scope.selection;

  const choose = (seasonNumbers: number[], parts: PartNumber[]) =>
    onChange({ ...scope, selection: { seasons: seasonNumbers, parts } });

  const toggleSeason = (season: Season, on: boolean) => {
    if (!chosen) return;
    const rest = chosen.seasons.filter((s) => s !== season.season);
    // A whole season replaces its single episodes; unticking it leaves only the held ones.
    const parts = chosen.parts.filter((p) => p.season !== season.season);
    if (on) choose([...rest, season.season].sort((a, b) => a - b), parts);
    else choose(rest, [...parts, ...season.episodes.filter((e) => e.held).map(({ season, number }) => ({ season, number }))]);
  };

  const toggleEpisode = (episode: Episode, on: boolean) => {
    if (!chosen) return;
    const others = chosen.parts.filter((p) => !(p.season === episode.season && p.number === episode.number));
    choose(chosen.seasons, on ? [...others, { season: episode.season, number: episode.number }] : others);
  };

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
          <button
            type="button"
            className={chosen ? "on" : undefined}
            onClick={() => !chosen && choose(seasons.map((s) => s.season), [])}
          >
            Choose seasons or episodes
          </button>
        </div>
      )}
      {seasons.length === 0 && (
        <p className="muted">Not matched yet: every episode</p>
      )}
      {chosen && (
        <ul className="scope-seasons">
          {seasons.map((season) => {
            const whole = chosen.seasons.includes(season.season);
            const open = season.episodes.filter((e) => !e.held);
            const held = season.episodes.length - open.length;
            const picked = open.filter((e) => inScope(scope, e)).length;
            return (
              <li key={season.season}>
                <label className="check">
                  <input type="checkbox" checked={whole} onChange={(e) => toggleSeason(season, e.target.checked)} />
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
                {!whole && (
                  <details open={picked > 0}>
                    <summary>Pick episodes</summary>
                    <ul className="scope-episodes">
                      {season.episodes.map((episode) => (
                        <li key={episode.number}>
                          {episode.held ? (
                            <span className="check held">
                              <span className="pill pill-done">{PART_STATE_LABEL.available}</span>
                              <EpisodeName episode={episode} />
                            </span>
                          ) : (
                            <label className="check">
                              <input
                                type="checkbox"
                                checked={inScope(scope, episode)}
                                onChange={(e) => toggleEpisode(episode, e.target.checked)}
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
      )}
      <label className="check future">
        <input type="checkbox" checked={scope.future} onChange={(e) => onChange({ ...scope, future: e.target.checked })} />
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
export function ScopePreview(props: { wanted: number; skipped: number; existing?: boolean }) {
  const { wanted, skipped, existing } = props;
  if (existing) {
    if (wanted === 0 && skipped === 0) return <p className="preview muted">No change</p>;
    const moves = [wanted > 0 && `wants ${countOf(wanted, "episode")} more`, skipped > 0 && `stops wanting ${countOf(skipped, "episode")}`];
    return (
      <p className="preview">
        Saving {moves.filter(Boolean).join(" and ")}
        {skipped > 0 && <span className="muted"> Files already in the library stay.</span>}
      </p>
    );
  }
  return (
    <p className="preview">
      {countOf(wanted, "episode")} wanted{skipped > 0 && `, ${countOf(skipped, "episode")} not`}
    </p>
  );
}
