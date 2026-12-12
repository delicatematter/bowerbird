import { useEffect, useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, Poster, Tags, toOperationError, useChoices, useLoad } from "../common";
import { Candidates } from "../pick";
import { Link, navigate } from "../router";
import { ScopePicker, ScopePreview, inScope, type Episode } from "../scope";
import type {
  Found,
  Kind,
  Scope,
  TitleLookupOutput,
  TitleSearchOutput,
  Want,
  WantMatchOutput,
} from "../types";
import { KIND_LABEL, isShow, placementWords, profileWords } from "../words";

const KINDS: Kind[] = ["film", "series", "daily_show", "anime"];

/** What will be wanted: a search result, or a name typed by hand that stays pending until matched. */
type Pick = { kind: Kind; name: string; year?: number; tmdb_id?: number; poster?: string | null };

export function AddWant() {
  const [kind, setKind] = useState<Kind>("film");
  const [name, setName] = useState("");
  const [year, setYear] = useState("");
  const [results, setResults] = useState<Found[]>();
  const [searching, setSearching] = useState(false);
  const [searchError, setSearchError] = useState<OperationError>();
  const [pick, setPick] = useState<Pick>();

  const typedYear = /^\d{4}$/.test(year.trim()) ? Number(year.trim()) : undefined;

  const search = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    setSearching(true);
    setSearchError(undefined);
    setResults(undefined);
    setPick(undefined);
    call<TitleSearchOutput>("title_search", { kind, name: name.trim(), year: typedYear })
      .then((found) => setResults(found.titles))
      .catch((e: unknown) => setSearchError(toOperationError(e)))
      .finally(() => setSearching(false));
  };

  return (
    <section>
      <div className="page-head">
        <h1>Add a film or show</h1>
      </div>
      <form className="toolbar" onSubmit={search}>
        <div className="segmented" role="group" aria-label="Kind">
          {KINDS.map((k) => (
            <button key={k} type="button" className={kind === k ? "on" : undefined} onClick={() => setKind(k)}>
              {KIND_LABEL[k]}
            </button>
          ))}
        </div>
        <input
          type="search"
          placeholder={`${KIND_LABEL[kind]} name`}
          value={name}
          onChange={(event) => setName(event.target.value)}
          autoFocus
        />
        <input
          className="year"
          inputMode="numeric"
          placeholder="Year"
          value={year}
          onChange={(event) => setYear(event.target.value)}
        />
        <button type="submit" className="primary" disabled={!name.trim() || searching}>
          Search
        </button>
      </form>

      {searching && <Loading />}
      {searchError && (
        <>
          <ErrorBox error={searchError} />
          <div className="panel">
            <p>
              You can still add it by name: it waits as <b>not matched yet</b> until the metadata source can find it.
            </p>
            <button
              type="button"
              onClick={() => setPick({ kind, name: name.trim(), year: typedYear })}
              disabled={!name.trim()}
            >
              Add “{name.trim()}”{typedYear ? ` (${typedYear})` : ""} as a {KIND_LABEL[kind].toLowerCase()}
            </button>
          </div>
        </>
      )}
      {results && results.length === 0 && (
        <p className="muted">Nothing found. Try another spelling, or leave the year out.</p>
      )}
      {results && results.length > 0 && !pick && (
        <Candidates
          found={results}
          onPick={(found) =>
            setPick({
              kind: found.kind,
              name: found.name,
              year: found.year ?? undefined,
              tmdb_id: found.ids.tmdb_id ?? undefined,
              poster: found.poster,
            })
          }
        />
      )}
      {pick && <WantForm key={`${pick.kind}:${pick.tmdb_id ?? pick.name}`} pick={pick} onBack={() => setPick(undefined)} />}
    </section>
  );
}

function WantForm({ pick, onBack }: { pick: Pick; onBack: () => void }) {
  const show = isShow(pick.kind);
  const choices = useChoices();
  const lookup = useLoad<TitleLookupOutput | undefined>(
    `title_lookup:${pick.kind}:${pick.tmdb_id}`,
    async () =>
      pick.tmdb_id == null
        ? undefined
        : call<TitleLookupOutput>("title_lookup", { kind: pick.kind, tmdb_id: pick.tmdb_id }),
    false,
  );

  const [profile, setProfile] = useState<string>();
  const [scope, setScope] = useState<Scope>({ selection: "all", future: true });
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<OperationError>();
  const [unmatched, setUnmatched] = useState<{ want: Want; error: OperationError }>();

  // Pick one once they load, so a person who does not care never has to.
  useEffect(() => {
    if (choices.status !== "ready") return;
    const { profiles, defaultProfileId } = choices.value;
    setProfile((current) => current ?? profiles.find((p) => p.id === defaultProfileId)?.id ?? profiles[0]?.id);
  }, [choices.status]);

  const looked = lookup.status === "ready" ? lookup.value : undefined;
  const episodes: Episode[] = (looked?.title.parts ?? []).flatMap((part) =>
    part.season != null && part.number != null ? [{ season: part.season, number: part.number, name: part.name }] : [],
  );
  const wanted = episodes.filter((episode) => inScope(scope, episode)).length;

  const save = async () => {
    if (!profile) return;
    setSaving(true);
    setError(undefined);
    try {
      const added = await call<Want>("want_add", {
        kind: pick.kind,
        name: pick.name,
        year: pick.year,
        ids: pick.tmdb_id != null ? { tmdb_id: pick.tmdb_id } : {},
        scope: show ? scope : undefined,
        profile_id: profile,
      });
      if (pick.tmdb_id != null && !added.matched) {
        // Matching now fills in the episodes. The Want is saved either way: a failure is a notice.
        const matched = await call<WantMatchOutput>("want_match", { want_id: added.id, tmdb_id: pick.tmdb_id }).catch(
          (e: unknown) => {
            setUnmatched({ want: added, error: toOperationError(e) });
            return undefined;
          },
        );
        if (!matched) return;
        const { parts, available } = matched.want.progress;
        // Everything was already on disk, so the Want is gone.
        if (parts > 0 && available === parts) return navigate(`/titles/${matched.want.title.id}`);
      }
      navigate(`/wants/${added.id}`);
    } catch (e) {
      setError(toOperationError(e));
      setSaving(false);
    }
  };

  if (unmatched) {
    return (
      <div className="panel want-form">
        <p className="notice">
          Added {pick.name}, but matching it to the metadata source failed: {unmatched.error.message}. It waits as{" "}
          <b>not matched yet</b>, and Bowerbird tries again on its own.
        </p>
        <div className="actions">
          <Link to={`/wants/${unmatched.want.id}`}>Open what is wanted of {pick.name}</Link>
        </div>
      </div>
    );
  }

  return (
    <div className="panel want-form">
      <div className="want-form-head">
        <Poster name={pick.name} url={pick.poster} small />
        <div className="want-form-title">
          <h2>
            {pick.name} {pick.year != null && <span className="muted">({pick.year})</span>}
          </h2>
          <p className="muted">
            {KIND_LABEL[pick.kind]}
            {pick.tmdb_id == null && " · not matched yet"}
          </p>
        </div>
        <button type="button" className="link" onClick={onBack}>
          Pick another
        </button>
      </div>

      {lookup.status === "failed" && <ErrorBox error={lookup.error} />}
      {looked?.known && (
        <p className="notice">
          {looked.known.want_id ? (
            <>
              Already wanted: adding again changes <Link to={`/wants/${looked.known.want_id}`}>what is wanted</Link>.
            </>
          ) : (
            <>
              Already <Link to={`/titles/${looked.known.title_id}`}>in the library</Link>: adding asks for what is
              missing.
            </>
          )}
        </p>
      )}
      {looked && (
        <>
          <h3>Tags</h3>
          <Tags tags={looked.tags} />
          <h3>Where it goes</h3>
          <p>{looked.placement ? placementWords(looked.placement) : "No library is set up yet."}</p>
        </>
      )}

      {choices.status === "loading" && <Loading />}
      {choices.status === "failed" && <ErrorBox error={choices.error} />}
      {choices.status === "ready" && (
        <>
          <h3>Quality</h3>
          <div className="choices" role="radiogroup" aria-label="Profile">
            {choices.value.profiles.map((p) => (
              <label key={p.id} className={p.id === profile ? "choice on" : "choice"}>
                <input type="radio" name="profile" checked={p.id === profile} onChange={() => setProfile(p.id)} />
                <span className="choice-name">
                  {p.id}
                  {p.origin === "config" && <span className="muted"> · yours</span>}
                </span>
                <span className="choice-words">{profileWords(p)}</span>
              </label>
            ))}
          </div>

          {show && (
            <>
              <h3>Episodes</h3>
              {lookup.status === "loading" && <Loading />}
              {lookup.status !== "loading" && (
                <>
                  <ScopePicker episodes={episodes} scope={scope} onChange={setScope} />
                  {episodes.length > 0 && <ScopePreview wanted={wanted} skipped={episodes.length - wanted} />}
                </>
              )}
            </>
          )}

          {error && <ErrorBox error={error} />}
          <div className="actions">
            <button type="button" className="primary" onClick={save} disabled={saving || !profile}>
              {saving ? "Adding…" : show ? "Want this show" : "Want this film"}
            </button>
          </div>
        </>
      )}
    </div>
  );
}
