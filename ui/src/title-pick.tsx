import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ErrorBox, Loading, StatePill, useAction } from "./common";
import type { PickAt } from "./release-pick";
import { ReleasePicker, TakeButton, headWords, useReleaseList } from "./release-picker";
import type { NotSearched, Part, Title, WantSearchOutput } from "./types";
import { RELEASE_CHOICE_LABEL, WANT_STATE_LABEL, episodeCode, isShow, seasonLabel } from "./words";

/**
 * Pick release on a Title or its Want: a film, or a show's season or episode, held or not. Taking a Release
 * replaces what is held. A show's season and episode start at `at`, else at the first season wanted.
 */
export function TitlePick(props: { title: Title; parts: Part[]; at: PickAt; onClose: () => void }) {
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
  const [season, setSeason] = useState<number | undefined>(at.season ?? seasons[0]);
  const [episode, setEpisode] = useState<number | undefined>(at.season != null ? at.episode : ownEpisode(seasons[0]));
  const numbers = [
    ...new Set([
      ...wanted.flatMap((part) => (part.season === season && part.number != null ? [part.number] : [])),
      ...(at.season === season && at.episode != null ? [at.episode] : []),
    ]),
  ].sort((a, b) => a - b);
  const [picked, setPicked] = useState<string>();
  const { pending: busy, error, run } = useAction();
  const asked: PickAt | undefined = !show ? {} : season === undefined ? undefined : { season, episode };
  const list = useReleaseList({ title_id: title.id }, asked, true);
  const head = headWords(list);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    panel.current?.scrollIntoView({ block: "nearest" });
  }, []);
  const [refused, setRefused] = useState<NotSearched>();
  const pick = (name?: string) => {
    setPicked(name);
    setRefused(undefined);
  };
  const take = () => {
    setRefused(undefined);
    run(
      () => call<WantSearchOutput>("want_search", { title_id: title.id, release_name: picked }),
      ({ not_searched }) => (not_searched ? setRefused(not_searched) : onClose()),
    );
  };
  return (
    <section className="panel" ref={panel}>
      <h2>{RELEASE_CHOICE_LABEL.pick}</h2>
      {show && (
        <div className="pick-at">
          <label htmlFor="pick-season">Season</label>
          <select
            id="pick-season"
            value={season}
            onChange={(e) => {
              setSeason(Number(e.target.value));
              setEpisode(ownEpisode(Number(e.target.value)));
              pick(undefined);
            }}
          >
            {seasons.map((one) => (
              <option key={one} value={one}>
                {seasonLabel(one)}
              </option>
            ))}
          </select>
          <label htmlFor="pick-episode">Episode</label>
          <select
            id="pick-episode"
            value={episode ?? ""}
            onChange={(e) => {
              setEpisode(e.target.value === "" ? undefined : Number(e.target.value));
              pick(undefined);
            }}
          >
            <option value="">Whole season</option>
            {numbers.map((number) => (
              <option key={number} value={number}>
                {episodeCode(season ?? null, number)}
              </option>
            ))}
          </select>
        </div>
      )}
      {list.loaded.status === "loading" && <Loading />}
      {list.loaded.status === "failed" && <ErrorBox error={list.loaded.error} />}
      {head && <p className="muted">{head}</p>}
      {list.loaded.status === "ready" && list.loaded.value && <ReleasePicker list={list.loaded.value} picked={picked} onPick={pick} />}
      {error && <ErrorBox error={error} />}
      <div className="actions">
        {refused && <StatePill state={refused} label={WANT_STATE_LABEL[refused]} />}
        {list.listed === "some" && (
          <TakeButton running={list.loaded.status === "ready" ? list.loaded.value?.running_release : null} picked={picked} busy={busy} onTake={take} />
        )}
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </section>
  );
}
