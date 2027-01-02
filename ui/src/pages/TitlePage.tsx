import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ButtonSecondary } from "../button";
import { anyLoading, Empty, ErrorBox, Loading, PathName, StatePill, readBack, useAction, useChoices, useLoad, useMediaPaths, whyWords, type Loaded } from "../common";
import { hasMark } from "../cleanup-state";
import { type FreeText, freeText, shownError } from "../free-text";
import { NotFound } from "../not-found";
import { DraftProvider } from "../fields";
import { FormHold } from "../form-hold";
import { Copies } from "../file-copies";
import { Help, tipText } from "../help";
import { named, touchesTitle, type LiveMessage } from "../live";
import { duplicateOf } from "../organizer";
import { isWantable } from "../rematch";
import { Link, redirect, useLocation } from "../router";
import type { Before } from "../save-cancel";
import { asks } from "../scope-adding";
import { AddDialog, SearchButton, addWant, type Pick } from "../search";
import { TitleSizes } from "../size-slider";
import { TableRow } from "../table-row";
import { DeleteSeasonsDialog, MatchDialog, MoveDialog, RemoveDialog, useRoots } from "../title-dialogs";
import { changesOf, deletesFiles, pending, seasonPicked, stillRefused, unsent, wantedAfter, type Refused as RefusedEdits, type TitleEdits } from "../title-draft";
import { TitleName, useAttempt, useSearchPlan, type HeadPanel } from "../title-head";
import { TitleLines } from "../title-lines";
import { TitlePick } from "../title-pick";
import { planDeletes, saveTitle, useLooks, usePlanned } from "../title-save";
import { SeasonTable } from "../title-seasons";
import { Refused } from "../title-refused";
import { TitleSide } from "../title-side";
import type {
  LibraryUnmatchedOutput,
  MatchAttempt,
  Title,
  TitleFile,
  TitleReadOutput,
  TitleListOutput,
  TitleRefreshOutput,
  TitleUpdateOutput,
  WantDetail,
  WarningListOutput,
} from "../types";
import { AttemptPick, picksChanged } from "../unmatched";
import { filesLeft, filesLeftLines, kindWord, NO_MATCH_LABEL, REMOVED_LABEL, UNMATCHABLE_SHORT, isShow, nameAndYear, spanMinutes, uncheckedLabel } from "../words";
import { History, useHistory } from "./TitleHistory";
import { wantableAgain } from "./Warnings";

/** The header tab a Title's page lights. */
type TitleTab = "library" | "wants";

export type LitTab = { titleId: string; tab: TitleTab };

/** A wanted Title that is not Held is not in the Library, so it belongs to Wants. */
function tabOf(loaded: Loaded<TitleReadOutput>): TitleTab | undefined {
  if (loaded.status === "loading") return undefined;
  if (loaded.status === "ready" && loaded.value.want && loaded.value.media_files.length === 0) return "wants";
  return "library";
}

/** A film or show: what its file is on the left, everything that can be set on the right, drafted until Save. */
export function TitlePage(props: { titleId: string; onTab: (lit: LitTab) => void }) {
  const { titleId, onTab } = props;
  const loaded = useLoad(
    `title_read:${titleId}`,
    () => call<TitleReadOutput>("title_read", { title_id: titleId, held_or_wanted: true }),
    // Its Want's words follow the settings too: a Tracker added is searched.
    (change, got) => touchesTitle(change, got) || (change.kind === "event" && change.event.name === "config.updated"),
  );
  const [left, setLeft] = useState<FreeText[]>();
  const tab = tabOf(loaded);
  useEffect(() => {
    if (tab) onTab({ titleId, tab });
  }, [titleId, tab, onTab]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  const { title } = loaded.value;
  return title.removed ? <Removed got={loaded.value} left={left} /> : <Opened key={titleId} got={loaded.value} onLeft={setLeft} />;
}

/** Drawn once what its lines stand on is in too, so none moves as it comes. */
function Opened({ got, onLeft }: { got: TitleReadOutput; onLeft: (reasons: FreeText[]) => void }) {
  const waits = anyLoading(useChoices(), useMediaPaths(), useAttempt(got.title), useSearchPlan(got.title), useHistory(got.title), useExtraVideos(got));
  // Once drawn it stays, whatever is read again.
  const drawn = useRef(false);
  drawn.current ||= !waits;
  return drawn.current ? <Drafted got={got} onLeft={onLeft} /> : <Loading />;
}

/** Asked for again, it comes back with the files it left (BEHAVIORS.md 1.7). Under it, each file the removal just now did not delete, with why. */
function Removed({ got, left = [] }: { got: TitleReadOutput; left?: FreeText[] }) {
  const { title } = got;
  const [asking, setAsking] = useState(false);
  const adding = useAction();
  const pick: Pick = { kind: title.kind, name: title.name, year: title.year ?? undefined, ids: title.ids, poster: title.poster };
  return (
    <>
      <Empty title={`${title.name} · ${REMOVED_LABEL}`}>
        {isWantable(title) ? (
          <button type="button" onClick={() => setAsking(true)}>
            Add {kindWord(title.kind).toLowerCase()}
          </button>
        ) : (
          <SearchButton>Search films and shows</SearchButton>
        )}
        {asking && (
          <AddDialog
            pick={pick}
            profileId={title.profile_id ?? undefined}
            adding={adding.pending}
            error={adding.error}
            onAdd={(chosen, profileId, scope, mediaPathId, tags, releaseName) =>
              adding.run(
                () => addWant(chosen, profileId, scope, mediaPathId, tags, releaseName),
                () => setAsking(false),
              )
            }
            onClose={() => {
              adding.clear();
              setAsking(false);
            }}
          />
        )}
      </Empty>
      {filesLeft(left).map(({ why, files }) => (
        <div key={why} className="remove-files">
          {files.length > 0 && <p className="tone-error">Not deleted:</p>}
          {files.map((path) => (
            <PathName key={path} path={path} file />
          ))}
          <p className="tone-error">{files.length > 0 ? why : `Not deleted. ${why}`}</p>
        </div>
      ))}
    </>
  );
}

/** The page over its draft: nothing is sent until Save, but for Search, Cancel…, Want it again and Remove…. */
function Drafted({ got, onLeft }: { got: TitleReadOutput; onLeft: (reasons: FreeText[]) => void }) {
  const { title, seasons, media_files: files, want } = got;
  const show = isShow(title.kind);
  const [typed, setTyped] = useState<TitleEdits>({});
  const edits = pending(got, typed);
  const [saveRefused, setRefused] = useState<RefusedEdits>({});
  const [saving, setSaving] = useState(false);
  const planned = usePlanned(got, edits, saving);
  const refused = { ...planned.refused, ...saveRefused };
  const [panel, setPanel] = useState<HeadPanel>();
  const [deleting, setDeleting] = useState<{ deleted: TitleUpdateOutput["deleted"]; answer: (go: boolean) => void }>();
  const roots = useRoots();
  const close = () => setPanel(undefined);
  // `?pick=`, a season and episode as `2.5`: a cancel's Choose another, from this page or another.
  const { path, query } = useLocation();
  const askedToPick = query.get("pick");
  useEffect(() => {
    if (askedToPick === null) return;
    const [season, episode] = askedToPick.split(".").filter(Boolean).map(Number);
    setPanel({ pick: { season, episode } });
    redirect(path);
  }, [askedToPick, path]);
  const setEdits = (next: TitleEdits) => {
    setTyped(next);
    setRefused((now) => stillRefused(now, edits, next));
  };
  const edit = (change: TitleEdits) => setEdits({ ...edits, ...change });
  /** A Save that deletes files asks first; every other goes at once. */
  const confirm: Before = async (shown) => {
    if (!deletesFiles(edits)) return true;
    const asked = await planDeletes(got, edits);
    if ("refused" in asked) {
      setRefused(asked.refused);
      return "refused";
    }
    if (asked.deleted.length === 0) return true;
    shown();
    return new Promise<boolean>((answer) => setDeleting({ deleted: asked.deleted, answer }));
  };
  const save = () => {
    setSaving(true);
    return send().finally(() => setSaving(false));
  };
  const send = async () => {
    const { saved, refused: said } = await saveTitle(got, edits);
    setRefused(said);
    // Until the page shows what was saved, letting go of an edit would show the old value again.
    await readBack();
    if (!saved) return false;
    // A file the server would not delete stays, and says why on its season.
    const deleted = changesOf(edits).filter((key) => key.startsWith("season.") && edits.seasons?.[Number(key.slice("season.".length))]?.delete);
    const left = filesLeftLines("Not deleted", saved.kept);
    if (left.length > 0) setRefused(Object.fromEntries(deleted.slice(0, 1).map((key) => [key, freeText(left.join(". "))])));
    setTyped((now) => unsent(now, typed));
    if (saved.title.id !== title.id) redirect(`/titles/${saved.title.id}`);
    return true;
  };
  const cancel = () => {
    setTyped({});
    setRefused({});
  };
  const parts = seasons.flatMap((group) => group.parts ?? []);
  const again = wantableAgain(got.file_incomplete);
  const gone = !show && parts[0]?.state === "skipped" ? got.file_gone.find((warning) => warning.parts.some(({ id }) => id === parts[0].id)) : undefined;
  const profileId = edits.profile ?? title.profile_id;
  const wanted = wantedAfter(got, edits);
  const looks = useLooks(got, edits);
  const seasonTable =
    seasons.length === 0 ? (
      <Empty title="No episodes" />
    ) : (
      <SeasonTable
        got={got}
        edits={edits}
        looks={looks}
        profileId={profileId}
        refused={refused}
        again={again}
        wantable={isWantable(title)}
        onEdits={setEdits}
        onPick={(season) => setPanel({ pick: { season } })}
      />
    );
  return (
    <article className="title-page">
      <TitleSide got={got} />
      <div className="title-main">
        <DraftProvider
          edits={{
            changes: changesOf(edits).length,
            before: confirm,
            save,
            cancel,
          }}
        >
          <header>
            <TitleName title={title} minutes={spanMinutes(parts[0]?.running)} cleanup={hasMark(got)} />
            {!want && <Unmatched title={title} />}
          </header>
          {gone && (
            <section className="panel file-gone">
              <div>
                <Link to={`/settings/warnings/${gone.id}`} className="tone-error">
                  File gone
                </Link>
                {gone.paths.map((path) => (
                  <PathName key={path} path={`${roots.get(gone.media_path_id ?? "") ?? ""}/${path}`} />
                ))}
              </div>
              {isWantable(title) && !wanted && <ButtonSecondary onClick={() => edit({ wanted: true })}>Want it again</ButtonSecondary>}
            </section>
          )}
          <TitleSizes got={got} profileId={profileId} />
          {show && seasonTable}
          <TitleLines got={got} edits={edits} looks={looks} refused={refused} planned={planned} again={again} onEdit={edit} onPanel={setPanel} />
          {/* None of these is part of the draft: a refused field here holds no Save. */}
          <FormHold>
            {want && <Refused title={title} parts={parts} want={want} />}
            {(!want || !want.matched) && <Identify title={title} want={want} />}
            {!show && files.length > 0 && <ExtraVideos got={got} />}
            <Unchecked files={files} />
            <History title={title} />
          </FormHold>
          {/* The draft's bar takes its place (style.css). */}
          <div className="page-remove">
            <ButtonSecondary onClick={() => setPanel({ remove: true })}>Remove…</ButtonSecondary>
          </div>
        </DraftProvider>
      </div>
      {deleting && (
        <DeleteSeasonsDialog
          title={title}
          deleted={deleting.deleted}
          onConfirm={() => deleting.answer(true)}
          onClose={() => {
            // After a confirm this answers nothing.
            deleting.answer(false);
            setDeleting(undefined);
          }}
        />
      )}
      {panel && "pick" in panel && (
        <TitlePick
          title={title}
          parts={parts}
          at={panel.pick}
          onClose={close}
          onChoose={(release, season) => (season === undefined ? edit({ release }) : setEdits(seasonPicked(got, edits, season, release)))}
        />
      )}
      {panel && "move" in panel && (
        <MoveDialog
          title={title}
          onClose={close}
          onChoose={(move) => {
            edit({ move });
            close();
          }}
        />
      )}
      {panel && "rematch" in panel && (
        <MatchDialog
          title={title}
          files={files}
          onClose={close}
          onChoose={(match) => {
            edit({ match });
            close();
          }}
        />
      )}
      {panel && "remove" in panel && <RemoveDialog title={title} files={files} wanted={!asks(want)} onLeft={onLeft} onClose={close} />}
    </article>
  );
}

function Unmatched({ title }: { title: Title }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  if (title.needs_pick) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" />
      </p>
    );
  }
  if (attempt?.not_found) {
    return (
      <p className="want-line">
        <StatePill state="needs_pick" label={NO_MATCH_LABEL} />
        <Help tip="title.no_match" about={NO_MATCH_LABEL} />
        <span className="muted">
          Searched: {nameAndYear(attempt.name, attempt.year)}
        </span>
      </p>
    );
  }
  if (attempt) return <LookupFailed attempt={attempt} />;
  return null;
}

/** The Metadata source could not be reached: why, a failed Retry's why once it has one. */
function LookupFailed({ attempt }: { attempt: MatchAttempt }) {
  const action = useAction();
  return (
    <p className="want-line">
      <span className="pill pill-trouble">Lookup failed</span>
      <span className="tone-error">{whyWords(action.error?.message ?? attempt.reason)}</span>
      <button
        type="button"
        disabled={action.pending}
        onClick={() => action.run(() => call<TitleRefreshOutput>("title_refresh", { title_id: attempt.title_id }))}
      >
        Retry
      </button>
    </p>
  );
}

/** Search and pick the match of a Title that has none; a refused match names the Title it is kept apart from. */
function Identify({ title, want }: { title: Title; want: WantDetail | null }) {
  const loaded = useAttempt(title);
  const attempt = loaded.status === "ready" ? loaded.value.items[0] : undefined;
  // With no close match to pick from, the Match line's own Search… is all there is.
  const refused = !want || want.last_attempt?.outcome === "refused";
  if (!attempt || (attempt.candidates.length === 0 && (attempt.not_found || !refused))) return null;
  return (
    <section className="panel">
      <AttemptPick attempt={attempt} head={<h2>Match</h2>} lead={<KeptApart title={title} attempt={attempt} />} />
    </section>
  );
}

const keptApartChanged = (titleId: string) => (change: LiveMessage) =>
  picksChanged(change) || (change.kind === "event" && named(change.event).titles.includes(titleId));

/**
 * Same as, for each open `not_merged` naming this Title, with its reason constant; else a pending Want's refusal. Then the
 * pair's files from Library Doctor's `duplicate`: Keep this removes the other Title and closes the Warning (8.48).
 */
function KeptApart({ title, attempt }: { title: Title; attempt: MatchAttempt }) {
  const warnings = useLoad(
    `warning_list:not_merged:${title.id}`,
    () => call<WarningListOutput>("warning_list", attempt.want_id ? { want_id: attempt.want_id } : { limit: 500 }),
    keptApartChanged(title.id),
  );
  const listed = useLoad(
    `title_list:findings:${title.id}`,
    () => call<TitleListOutput>("title_list", { name: title.name, held: true, limit: 20 }),
    keptApartChanged(title.id),
  );
  const pairs = (warnings.status === "ready" ? warnings.value.items : []).filter(
    (warning) => warning.kind === "not_merged" && (warning.title?.id === title.id || (warning.titles ?? []).some((other) => other.id === title.id)),
  );
  const row = listed.status === "ready" ? listed.value.items.find((item) => item.title.id === title.id) : undefined;
  const duplicate = row && duplicateOf(row.findings);
  // Without a Want the head's Lookup failed already shows the reason.
  const refused = attempt.want_id && !attempt.not_found && attempt.candidates.length === 0 && attempt.reason;
  return (
    <>
      {pairs.map((warning) => {
        const other = warning.title?.id === title.id ? warning.titles?.[0] : warning.title;
        if (!other) return null;
        return (
          <p key={warning.id}>
            Same as <Link to={`/titles/${other.id}`}>{nameAndYear(other.name, other.year)}</Link>
            {warning.kept_apart && <> · {tipText(`kept_apart.${warning.kept_apart}`)}</>}
          </p>
        );
      })}
      {pairs.length === 0 && refused && <p className="muted">{shownError(refused)}</p>}
      {duplicate?.files && <Copies files={duplicate.files} />}
    </>
  );
}

/** Files whose format Bowerbird cannot read: it never saw inside them. */
function Unchecked({ files }: { files: TitleFile[] }) {
  const unchecked = files.filter((file) => file.unchecked != null);
  if (unchecked.length === 0) return null;
  return (
    <section className="panel">
      <h2>Unchecked</h2>
      <table>
        <tbody>
          {unchecked.map((file) => (
            <TableRow rowStyle="plain" key={file.id}>
              <td>
                <PathName path={file.path} />
              </td>
              <td className="muted">{uncheckedLabel(file)}</td>
            </TableRow>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** The other videos beside a film's files; it asks nothing for a show. */
function useExtraVideos({ title, media_files }: TitleReadOutput) {
  const files = isShow(title.kind) ? [] : media_files;
  // Each folder once: a film's pieces share theirs.
  const folders = new Map<string, { media_path_id: string; under: string }>();
  for (const file of files) {
    const slash = file.path.lastIndexOf("/");
    if (slash < 0) continue;
    const under = file.path.slice(0, slash);
    folders.set(`${file.media_path_id}/${under}`, { media_path_id: file.media_path_id, under });
  }
  return useLoad(
    `library_unmatched:extra:${[...folders.keys()].join("|")}`,
    () =>
      Promise.all(
        [...folders.values()].map((folder) =>
          call<LibraryUnmatchedOutput>("library_unmatched", { ...folder, reasons: ["extra_video"], limit: 500 }),
        ),
      ),
    (change) => change.kind === "event" && change.event.name === "media_path.scanned",
  );
}

/** Other videos the last scan found beside the film's file and left alone. */
function ExtraVideos({ got }: { got: TitleReadOutput }) {
  const loaded = useExtraVideos(got);
  if (loaded.status !== "ready") return null;
  const skipped = loaded.value.flatMap((page) => page.items);
  if (skipped.length === 0) return null;
  return (
    <section className="panel">
      <h2>Not used</h2>
      <table>
        <tbody>
          {skipped.map((unmatched) => (
            <TableRow rowStyle="plain" key={`${unmatched.media_path_id}/${unmatched.path}`}>
              <td>
                <PathName path={unmatched.path} />
              </td>
              <td>
                <span className="muted">{UNMATCHABLE_SHORT[unmatched.reason]}</span> · <Link to="/?unmatched">Import</Link>
              </td>
            </TableRow>
          ))}
        </tbody>
      </table>
    </section>
  );
}

