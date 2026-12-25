// The films or shows a typed name finds, to pick one: Change match on a Title's page and in the Import list.
import { call } from "./api";
import { ErrorBox, Loading, Poster, useLoad, useSettled, type Loaded } from "./common";
import { Lengths } from "./pick";
import type { Found, Kind, MetadataSearchOutput } from "./types";
import { kindWord, MATCHED_NOW, withoutYear } from "./words";

/** `held`: the held film's running time in seconds, to compare each found film's with. The search waits while it is `reading`. */
export function useMatchSearch(kind: Kind, typed: string, held: number | undefined, reading = false): { found: Loaded<Found[]>; named: boolean; held?: number } {
  const name = useSettled(typed.trim());
  const found = useLoad(
    `metadata_search:match:${kind}:${name}:${reading ? "reading" : !!held}`,
    async () => (name && !reading ? (await call<MetadataSearchOutput>("metadata_search", { kind, name, running: held ? true : undefined })).titles : []),
    false,
  );
  return { found: reading ? { status: "loading" } : found, named: name !== "", held };
}

/** `isNow`: the match as it stands, chosen until another is picked. */
export function MatchList(props: ReturnType<typeof useMatchSearch> & { picked?: Found; isNow: (one: Found) => boolean; onPick: (one: Found) => void }) {
  const { found, named, held, picked, isNow, onPick } = props;
  return (
    <div className="dialog-scroll">
      {found.status === "loading" && <Loading />}
      {found.status === "failed" && <ErrorBox error={found.error} />}
      {found.status === "ready" && found.value.length === 0 && named && <p className="tone-info">Nothing found</p>}
      {found.status === "ready" && (
        <div className="match-list">
          {found.value.map((one) => {
            const { title, known } = one;
            const now = isNow(one);
            const listed = held ? title.parts[0]?.running_minutes : undefined;
            return (
              <button key={JSON.stringify(title.ids)} type="button" className="match-row" aria-pressed={picked ? JSON.stringify(picked.title.ids) === JSON.stringify(title.ids) : now} onClick={() => onPick(one)}>
                <Poster url={title.poster} small />
                <span>
                  <span className="type-control">{withoutYear(title.name, title.year)}</span>
                  <span className="type-small tone-info">
                    {[`${kindWord(title.kind)} ${title.year ?? ""}`.trim(), now ? MATCHED_NOW : known && !known.removed && (known.held ? "in the Library" : "wanted")].filter(Boolean).join(", ")}
                  </span>
                  {held && listed ? (
                    <span className="type-small tone-info">
                      <Lengths held={held} listed={listed} />
                    </span>
                  ) : null}
                </span>
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}
