// The Scope picker, shared by adding a Want and changing one on the show page.
import type { PartNumber, Scope } from "./types";
import { episodeCode, pad, seasonLabel } from "./words";

export type Episode = PartNumber & { name?: string | null };

type Season = { season: number; episodes: Episode[] };

function bySeason(episodes: Episode[]): Season[] {
  const seasons = new Map<number, Episode[]>();
  for (const episode of episodes) {
    seasons.set(episode.season, [...(seasons.get(episode.season) ?? []), episode]);
  }
  return [...seasons]
    .sort(([a], [b]) => a - b)
    .map(([season, list]) => ({ season, episodes: list.sort((a, b) => a.number - b.number) }));
}

/** Whether a known episode is in the Scope's Selection; `future` only reaches later ones. */
export function inScope(scope: Scope, episode: PartNumber): boolean {
  const selection = scope.selection;
  if (selection === "all") return true;
  return (
    selection.seasons.includes(episode.season) ||
    selection.parts.some((p) => p.season === episode.season && p.number === episode.number)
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

  const choose = (seasonNumbers: number[], parts: PartNumber[]) =>
    onChange({ ...scope, selection: { seasons: seasonNumbers, parts } });

  const toggleSeason = (season: Season, on: boolean) => {
    if (!chosen) return;
    const rest = chosen.seasons.filter((s) => s !== season.season);
    // A whole season replaces its single episodes, so unticking it leaves none behind.
    const parts = chosen.parts.filter((p) => p.season !== season.season);
    choose(on ? [...rest, season.season].sort((a, b) => a - b) : rest, parts);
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
        <p className="muted">
          The episodes are known once the show is matched. Until then it takes every episode; you can narrow it
          from the show's page.
        </p>
      )}
      {chosen && (
        <ul className="scope-seasons">
          {seasons.map((season) => {
            const whole = chosen.seasons.includes(season.season);
            const picked = chosen.parts.filter((p) => p.season === season.season).length;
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
                          ? `${picked} of ${season.episodes.length} episodes`
                          : `${season.episodes.length} episodes`}
                    </span>
                  </span>
                </label>
                {!whole && (
                  <details open={picked > 0}>
                    <summary>Pick episodes</summary>
                    <ul className="scope-episodes">
                      {season.episodes.map((episode) => (
                        <li key={episode.number}>
                          <label className="check">
                            <input
                              type="checkbox"
                              checked={inScope(scope, episode)}
                              onChange={(e) => toggleEpisode(episode, e.target.checked)}
                            />
                            <span>
                              <code>{episodeCode(episode.season, episode.number) || pad(episode.number)}</code>{" "}
                              {episode.name}
                            </span>
                          </label>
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
        <span>
          New episodes join when they are announced
          {chosen && <span className="muted"> (a ticked season takes its new episodes either way)</span>}
        </span>
      </label>
    </div>
  );
}

const plural = (n: number) => `${n} ${n === 1 ? "episode" : "episodes"}`;

/** What saving does: for a new Want counted here, for an existing one from `want_rescope`'s plan. */
export function ScopePreview(props: { wanted: number; skipped: number; existing?: boolean }) {
  const { wanted, skipped, existing } = props;
  if (existing) {
    if (wanted === 0 && skipped === 0) return <p className="preview muted">Saving changes no episodes.</p>;
    const moves = [wanted > 0 && `wants ${plural(wanted)} more`, skipped > 0 && `stops wanting ${plural(skipped)}`];
    return (
      <p className="preview">
        Saving {moves.filter(Boolean).join(" and ")}.
        {skipped > 0 && <span className="muted"> Files already in the library stay.</span>}
      </p>
    );
  }
  return (
    <p className="preview">
      {plural(wanted)} wanted{skipped > 0 && `, ${plural(skipped)} not`}.
    </p>
  );
}
