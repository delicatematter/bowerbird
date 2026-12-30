import { useState } from "react";
import { call } from "./api";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { ErrorBox, Loading, ReleaseName, StatePill, type Loaded, useAction, useLoad } from "./common";
import { useClientDown } from "./hard-errors";
import { Help, tipText } from "./help";
import { touchesTitle } from "./live";
import { HitAndRuns } from "./hit-and-runs";
import { Modal } from "./modal";
import { openingSeason, type PickAt } from "./release-pick";
import { ReleasePicker, headWords, useReleaseList } from "./release-picker";
import { TrackerLine } from "./tracker-line";
import type { Picked } from "./title-draft";
import type { DatedPart, ListedRelease, NotSearched, Part, Title, TitleReadOutput, TitleSetPickOutput } from "./types";
import { ATTEMPT_OUTCOME_LABEL, WANTED_LABEL, dotJoined, episodeCode, episodesLabel, isShow, seasonLabel, sizeTextLabel, withoutYear } from "./words";

/**
 * Choose on a Title or its Want: a film, or a show's season or episode, held or not. A show's season and episode
 * start at `at`, else at `openingSeason`; one opened at a season stays on it. Warnings pass plain Parts, which carry no
 * `out`, and set `at` themselves. With `onChoose` the page takes the Release; else Choose asks for it at once, and
 * `onTaken` gets its words: Taken, then the episodes it widened the Want by.
 */
export function TitlePick(props: { title: Title; parts: (Part | DatedPart)[]; at: PickAt; onClose: () => void; onChoose?: (picked: Picked, season?: number) => void; onTaken?: (words: string) => void }) {
  const { title, parts, at, onClose, onChoose, onTaken } = props;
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
  // Every episode of the season, Not wanted too: a pick may take a Release of one the Want leaves out (BEHAVIORS
  // 1.13). A Warning passes only its own. A season served without Parts is read as the Title page reads it on opening.
  const served = parts.some((part) => part.season === season);
  const read = useSeasonRead(title.id, show && !served ? season : undefined);
  const ofSeason = served ? parts : read.status === "ready" ? partsOf(read.value, season) : [];
  const numbers = [
    ...new Set([
      ...ofSeason.flatMap((part) => (part.season === season && part.number != null ? [part.number] : [])),
      ...(at.season === season && at.episode != null ? [at.episode] : []),
    ]),
  ].sort((a, b) => a - b);
  const asked: PickAt | undefined = !show ? {} : season === undefined ? undefined : { season, episode };
  const list = useReleaseList({ title_id: title.id }, asked, true);
  const listKey = JSON.stringify(asked);
  const [taken, setTaken] = useState<{ of: string; release: ListedRelease | undefined }>();
  // A pick holds only for the list it was made in.
  const picked = taken?.of === listKey ? taken.release : undefined;
  const action = useAction();
  const [refused, setRefused] = useState<NotSearched>();
  // One rule for every row: with the client down nothing can be taken, and the cause shows once.
  const clientDown = useClientDown();
  const { loaded } = list;
  const releases = loaded.status === "ready" ? loaded.value : undefined;
  const choose = () => {
    if (!picked) return;
    if (onChoose) {
      onChoose({ name: picked.name, sizeText: sizeTextLabel(picked.size) }, season);
      onClose();
      return;
    }
    setRefused(undefined);
    void action.run(
      () => call<TitleSetPickOutput>("title_set_pick", { title_id: title.id, release_name: picked.name }),
      (answer) => {
        if (answer.not_searched) return setRefused(answer.not_searched);
        onTaken?.(dotJoined([ATTEMPT_OUTCOME_LABEL.taken, answer.widened.length > 0 && `${WANTED_LABEL} ${episodesLabel(answer.widened)}`]));
        onClose();
      },
    );
  };
  const head = headWords(list);
  const heading = `Choose for ${withoutYear(title.name, title.year)}${at.season == null ? "" : `, ${seasonLabel(at.season).toLowerCase()}`}`;
  return (
    <Modal label={heading} className="pick-dialog" busy={list.listed === "loading"} onClose={onClose}>
      <div className="dialog-head">
        <h2>{heading}</h2>
      </div>
      <div className="pick-top">
        {show && at.season == null && (
          <select
            aria-label="Season"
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
        )}
        {show && (
          <select aria-label="Episode" value={episode ?? ""} onChange={(e) => setEpisode(e.target.value === "" ? undefined : Number(e.target.value))}>
            <option value="">Whole season</option>
            {numbers.map((number) => (
              <option key={number} value={number}>
                {episodeCode(season ?? null, number)}
              </option>
            ))}
          </select>
        )}
        {releases && <TrackerLine list={releases} />}
      </div>
      <div className="dialog-scroll">
        {loaded.status === "loading" && <Loading />}
        {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
        {head && <p className="muted">{head}</p>}
        {releases && <ReleasePicker list={releases} season={season !== undefined && episode === undefined} picked={picked?.name} onPick={(release) => setTaken({ of: listKey, release })} />}
      </div>
      {releases?.running_release && (
        <p className="tone-info">
          Replaces the running download <ReleaseName name={releases.running_release} />
        </p>
      )}
      {releases?.hit_and_run && <HitAndRuns lines={[releases.hit_and_run]} />}
      {clientDown && !!releases?.releases.length && <p className="trouble">{clientDown}</p>}
      {/* Above the buttons: the list mostly fills the window, and a box under them would push them up (rule 34). */}
      {action.error && <ErrorBox error={action.error} />}
      <div className="actions">
        <span className="choose-button">
          <ButtonPrimary disabled={!picked || !!clientDown || action.pending} onClick={choose}>
            Choose
          </ButtonPrimary>
          <Help
            about="Choose"
            text={tipText(`choose.${onChoose ? "save" : "now"}${title.locked ? "_locked" : ""}`)}
          />
        </span>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
        {refused && <StatePill state={refused} />}
      </div>
    </Modal>
  );
}

/** A season `title_read` served without its Parts, read alone; nothing while `season` is undefined.
 *  Lives here, not in TitlePage, so TitlePick needs no page import. */
export function useSeasonRead(titleId: string, season: number | undefined): Loaded<TitleReadOutput | undefined> {
  return useLoad(
    season === undefined ? "title_read:season:off" : `title_read:${titleId}:season:${season}`,
    async () => (season === undefined ? undefined : call<TitleReadOutput>("title_read", { title_id: titleId, seasons: [season] })),
    (change, got) => !!got && touchesTitle(change, got),
  );
}

/** The Parts of `season` in a season read; none before it is in. */
export function partsOf(read: TitleReadOutput | undefined, season: number | undefined): DatedPart[] {
  return read?.seasons.find((group) => group.season === season)?.parts ?? [];
}
