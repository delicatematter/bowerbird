import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ErrorBox, Loading, StatePill, useAction } from "./common";
import type { PickAt } from "./release-pick";
import { ReleasePicker, TakeButton, nothingWords, useReleaseList } from "./release-picker";
import type { NotSearched, Title, WantSearchOutput } from "./types";
import { RELEASE_CHOICE_LABEL, WANT_STATE_LABEL, episodeCode, seasonLabel } from "./words";

/** Pick release on a Title: a film, a season or an episode, held or not. Taking a Release replaces what is held. */
export function TitlePick(props: { title: Title; at: PickAt; onClose: () => void }) {
  const { title, at, onClose } = props;
  const [picked, setPicked] = useState<string>();
  const { pending: busy, error, run } = useAction();
  const list = useReleaseList({ title_id: title.id }, at, true);
  const nothing = nothingWords(list);
  const panel = useRef<HTMLElement>(null);
  useEffect(() => {
    panel.current?.scrollIntoView({ block: "nearest" });
  }, []);
  const [refused, setRefused] = useState<NotSearched>();
  const pick = (name: string) => {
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
  const which = at.season == null ? "" : at.episode == null ? ` · ${seasonLabel(at.season)}` : ` · ${episodeCode(at.season, at.episode)}`;
  return (
    <section className="panel" ref={panel}>
      <h2>
        {RELEASE_CHOICE_LABEL.pick}
        {which}
      </h2>
      {list.loaded.status === "loading" && <Loading />}
      {list.loaded.status === "failed" && <ErrorBox error={list.loaded.error} />}
      {nothing && <p className="muted">{nothing}</p>}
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
