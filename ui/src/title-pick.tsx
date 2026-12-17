import { useState } from "react";
import { call } from "./api";
import { sayTaken } from "./notice";
import { openingSeason, type PickAt } from "./release-pick";
import { PickPanel, useReleaseList } from "./release-picker";
import type { DatedPart, Part, Title, WantSearchOutput } from "./types";
import { RELEASE_CHOICE_LABEL, episodeCode, isShow, seasonLabel } from "./words";

/**
 * Pick Release on a Title or its Want: a film, or a show's season or episode, held or not. Taking a Release
 * replaces what is held. A show's season and episode start at `at`, else at `openingSeason`. Warnings pass
 * plain Parts, which carry no `out`, and set `at` themselves.
 */
export function TitlePick(props: { title: Title; parts: (Part | DatedPart)[]; at: PickAt; onClose: () => void }) {
  const { title, parts, at, onClose } = props;
  const show = isShow(title.kind);
  const wanted = parts.filter((part) => part.state !== "skipped" && part.season != null);
  const seasons = [...new Set([...wanted.map((part) => part.season as number), ...(at.season == null ? [] : [at.season])])].sort((a, b) => a - b);
  // A season of two or more episodes with one wanted opens on that episode: Whole season would take the rest too.
  const ownEpisode = (season?: number) => {
    const own = wanted.filter((part) => part.season === season);
    const whole = parts.filter((part) => part.season === season);
    return own.length === 1 && whole.length > 1 ? (own[0].number ?? undefined) : undefined;
  };
  const opening = at.season ?? openingSeason(seasons, wanted);
  const [season, setSeason] = useState<number | undefined>(opening);
  const [episode, setEpisode] = useState<number | undefined>(at.season != null ? at.episode : ownEpisode(opening));
  // Every episode of the season in `parts` (a Warning passes only its own), Not wanted too: a pick may take a
  // Release of one the Want leaves out (BEHAVIORS 1.13).
  // #2522: a season the Title page reads only on opening is not in `parts`.
  const numbers = [
    ...new Set([
      ...parts.flatMap((part) => (part.season === season && part.number != null ? [part.number] : [])),
      ...(at.season === season && at.episode != null ? [at.episode] : []),
    ]),
  ].sort((a, b) => a - b);
  const asked: PickAt | undefined = !show ? {} : season === undefined ? undefined : { season, episode };
  const list = useReleaseList({ title_id: title.id }, asked, true);
  return (
    <PickPanel
      heading={RELEASE_CHOICE_LABEL.pick}
      list={list}
      take={(name) => call<WantSearchOutput>("want_search", { title_id: title.id, release_name: name })}
      onTaken={(answer) => {
        sayTaken(title, answer);
        onClose();
      }}
      onClose={onClose}
    >
      {show && (
        <div className="pick-at">
          <label htmlFor="pick-season">Season</label>
          <select
            id="pick-season"
            value={season}
            onChange={(e) => {
              setSeason(Number(e.target.value));
              setEpisode(ownEpisode(Number(e.target.value)));
            }}
          >
            {seasons.map((one) => (
              <option key={one} value={one}>
                {seasonLabel(one)}
              </option>
            ))}
          </select>
          <label htmlFor="pick-episode">Episode</label>
          <select id="pick-episode" value={episode ?? ""} onChange={(e) => setEpisode(e.target.value === "" ? undefined : Number(e.target.value))}>
            <option value="">Whole season</option>
            {numbers.map((number) => (
              <option key={number} value={number}>
                {episodeCode(season ?? null, number)}
              </option>
            ))}
          </select>
        </div>
      )}
    </PickPanel>
  );
}
