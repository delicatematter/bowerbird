import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ButtonSecondary } from "../button";
import { Empty, ErrorBox, Loading, PathName, StatePill, readBack, useAction, useChoices, useLoad, useMediaPaths, type Loaded } from "../common";
import { NotFound } from "../not-found";
import { DraftProvider } from "../fields";
import { FormHold } from "../form-hold";
import { FileCopies } from "../file-copies";
import { keepChange } from "../file-keep";
import { Help } from "../help";
import { leastWait } from "../least-wait";
import { named, touchesTitle, type LiveMessage } from "../live";
import { duplicateOf } from "../organizer";
import { isWantable } from "../rematch";
import { Link, redirect, useLocation } from "../router";
import type { Before } from "../save-cancel";
import { asks } from "../scope-adding";
import { AddDialog, SearchButton, addWant, type Pick } from "../search";
import { TitleSizes, useAim } from "../size-slider";
import { TableRow } from "../table-row";
import { MatchDialog, MoveDialog, RemoveDialog, useRoots } from "../title-dialogs";
import { changesOf, draftedWords, editName, pending, seasonPicked, settingsOf, unsent, wantedAfter, type EditKey, type TitleEdits } from "../title-draft";
import { TitleName, useAttempt, useSearchPlan, type HeadPanel } from "../title-head";
import { TitleLines } from "../title-lines";
import { TitlePick } from "../title-pick";
import { TitlePreviewDialog } from "../title-preview";
import { planSave, saveTitle, type Refused as RefusedEdits, useLooks } from "../title-save";
import { SeasonTable } from "../title-seasons";
import { Refused } from "../title-refused";
import { TitleSide } from "../title-side";
import type {
  FileAt,
  FileCopy,
  LibraryUnmatchedOutput,
  MatchAttempt,
  TaskAddOutput,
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
import { kindWord, NO_MATCH_LABEL, REMOVED_LABEL, UNMATCHABLE_SHORT, isShow, nameAndYear, shownError, spanMinutes, uncheckedLabel } from "../words";
import { History } from "./TitleHistory";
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
  const tab = tabOf(loaded);
  useEffect(() => {
    if (tab) onTab({ titleId, tab });
  }, [titleId, tab, onTab]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") {
    if (loaded.error.kind === "not_found") return <NotFound />;
    return <ErrorBox error={loaded.error} />;
  }
  if (loaded.value.title.removed) return <Removed got={loaded.value} />;
  return <Opened key={titleId} got={loaded.value} />;
}

/** Drawn once what its lines stand on is in too, so none moves as it comes. */
function Opened({ got }: { got: TitleReadOutput }) {
  const waits = [useChoices(), useMediaPaths(), useAttempt(got.title), useSearchPlan(got.title)].some((loaded) => loaded.status === "loading");
  // Once drawn it stays, whatever is read again.
  const drawn = useRef(false);
  drawn.current ||= !waits;
  return drawn.current ? <Drafted got={got} /> : <Loading />;
}

/** Asked for again, it comes back with the files it left (BEHAVIORS.md 1.7). */
function Removed({ got }: { got: TitleReadOutput }) {
  const { title } = got;
  const [asking, setAsking] = useState(false);
  const adding = useAction();
  const pick: Pick = { kind: title.kind, name: title.name, year: title.year ?? undefined, ids: title.ids, poster: title.poster };
  return (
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
  );
}

const editAt = (edits: TitleEdits, key: EditKey) => (key.startsWith("season.") ? edits.seasons?.[Number(key.slice("season.".length))] : edits[key as keyof TitleEdits]);

/** The page over its draft: nothing is sent until Preview's Save, but for Search, Cancel…, Want it again and Remove…. */
function Drafted({ got }: { got: TitleReadOutput }) {
  const { title, seasons, media_files: files, want } = got;
  const show = isShow(title.kind);
  const [typed, setTyped] = useState<TitleEdits>({});
  const edits = pending(got, typed);
  const [refused, setRefused] = useState<RefusedEdits>({});
  const [panel, setPanel] = useState<HeadPanel>();
  // With the edits it was asked for: the Live stream may settle one meanwhile.
  const [previewing, setPreviewing] = useState<{ of: TitleEdits; plan?: TitleUpdateOutput; refused?: [string, string][]; answer: (go: boolean) => void }>();
  const roots = useRoots();
  const aim = useAim(got);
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
    // A refusal is about the value it was given.
    setRefused((now) => Object.fromEntries(Object.entries(now).filter(([key]) => editAt(next, key as EditKey) === editAt(edits, key as EditKey))));
  };
  const edit = (change: TitleEdits) => setEdits({ ...edits, ...change });
  /** Answers whether to save, once the person has read what that does. */
  const preview: Before = async (shown) => {
    let answer = (_go: boolean) => {};
    const answered = new Promise<boolean>((resolve) => (answer = resolve));
    setPreviewing({ of: edits, answer });
    // Cancel answers before the plan does.
    const asked = await Promise.race([answered.then(() => undefined), leastWait(planSave(got, edits))]);
    if (!asked) return false;
    const { plan, refused: said } = asked;
    setRefused(said);
    if (!plan) {
      setPreviewing({ of: edits, refused: Object.entries(said).map(([key, why]) => [editName(edits, key as EditKey), why ?? ""]), answer });
      return "refused";
    }
    shown();
    setPreviewing({ of: edits, plan, answer });
    return answered;
  };
  const save = async () => {
    const { saved, refused: said } = await saveTitle(got, edits);
    setRefused(said);
    // Until the page shows what was saved, letting go of an edit would show the old value again.
    await readBack();
    if (!saved) return false;
    // A file the server would not delete stays, and says why on its season.
    const deleted = changesOf(edits).filter((key) => key.startsWith("season.") && edits.seasons?.[Number(key.slice("season.".length))]?.delete);
    if (saved.kept.length > 0) setRefused(Object.fromEntries(deleted.slice(0, 1).map((key) => [key, saved.kept.join(", ")])));
    setTyped((now) => unsent(now, typed));
    if (saved.title.id !== title.id) redirect(`/titles/${saved.title.id}`);
    return true;
  };
  const cancel = () => {
    setTyped({});
    setRefused({});
  };
  const answer = (go: boolean) => {
    previewing?.answer(go);
    setPreviewing(undefined);
  };
  const parts = seasons.flatMap((group) => group.parts ?? []);
  const again = wantableAgain(got.file_incomplete);
  const gone = !show && parts[0]?.state === "skipped" ? got.file_gone.find((warning) => warning.parts.some(({ id }) => id === parts[0].id)) : undefined;
  const film = edits.move?.folder && !show && edits.move.files.length === 1 ? edits.move.files[0].path.slice(edits.move.folder.length + 1) : undefined;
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
            submit: "Preview",
            before: preview,
            save,
            cancel,
          }}
        >
          <header>
            <TitleName title={title} minutes={spanMinutes(parts[0]?.running)} />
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
          <TitleLines got={got} edits={edits} looks={looks} refused={refused} again={again} onEdit={edit} onPanel={setPanel} />
          {/* None of these is part of the draft: a refused field here holds no Save. */}
          <FormHold>
            {want && <Refused title={title} parts={parts} want={want} />}
            {(!want || !want.matched) && <Identify title={title} want={want} />}
            {!show && files.length > 0 && <ExtraVideos files={files} />}
            <Unchecked files={files} />
            <History title={title} />
          </FormHold>
          {/* The draft's bar takes its place (style.css). */}
          <div className="page-remove">
            <ButtonSecondary onClick={() => setPanel({ remove: true })}>Remove…</ButtonSecondary>
          </div>
        </DraftProvider>
      </div>
      {previewing && (
        <TitlePreviewDialog plan={previewing.plan} refused={previewing.refused} settings={previewing.plan ? settingsOf(got, previewing.of, previewing.plan, aim) : []}
          // As the Download line: a running Download or a picked Release stands there instead.
          looks={!previewing.plan || previewing.of.release || got.downloads.length > 0 ? undefined : draftedWords(got, previewing.of, previewing.plan.looks)}
          deletes={Object.values(previewing.of.seasons ?? {}).some((season) => season.delete)} film={film} copies={previewing.of.move?.copies} onSave={() => answer(true)} onCancel={() => answer(false)} />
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
      {panel && "remove" in panel && <RemoveDialog title={title} files={files} wanted={!asks(want)} onClose={close} />}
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

/** The Metadata source could not be reached: why behind the question mark, a failed Retry's why once it has one. */
function LookupFailed({ attempt }: { attempt: MatchAttempt }) {
  const action = useAction();
  return (
    <p className="want-line">
      <span className="pill pill-trouble">Lookup failed</span>
      <Help text={shownError(action.error?.message ?? attempt.reason)} about="Lookup failed" />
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
            {" · "}
            <code>{warning.kept_apart ?? "kept_apart"}</code>
            <Help tip={`kept_apart.${warning.kept_apart ?? "kept_apart"}`} about={warning.kept_apart ?? "kept_apart"} />
          </p>
        );
      })}
      {pairs.length === 0 && refused && <p className="muted">{shownError(refused)}</p>}
      {duplicate?.files && <KeepOne files={duplicate.files} />}
    </>
  );
}

/** The pair's files, Keep this queuing `file.keep` at once, as the Import tab does. */
function KeepOne({ files }: { files: FileCopy[] }) {
  const [kept, setKept] = useState<FileAt>();
  const keep = useAction();
  const choose = (file: FileCopy) => {
    const at = { media_path_id: file.media_path_id, path: file.path };
    setKept(at);
    keep.run(async () => {
      const answer = await call<TaskAddOutput>("task_add", { changes: [keepChange(files, at)] });
      const refused = answer.items[0]?.refused;
      if (refused) throw new Error(refused);
    });
  };
  return (
    <>
      <FileCopies files={files} kept={kept} onKeep={choose} disabled={keep.pending} />
      {keep.error && <ErrorBox error={keep.error} />}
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

/** Other videos the last scan found beside the film's file and left alone. */
function ExtraVideos({ files }: { files: TitleFile[] }) {
  // Each folder once: a film's pieces share theirs.
  const folders = new Map<string, { media_path_id: string; under: string }>();
  for (const file of files) {
    const slash = file.path.lastIndexOf("/");
    if (slash < 0) continue;
    const under = file.path.slice(0, slash);
    folders.set(`${file.media_path_id}/${under}`, { media_path_id: file.media_path_id, under });
  }
  const loaded = useLoad(
    `library_unmatched:extra:${[...folders.keys()].join("|")}`,
    () =>
      Promise.all(
        [...folders.values()].map((folder) =>
          call<LibraryUnmatchedOutput>("library_unmatched", { ...folder, reasons: ["extra_video"], limit: 500 }),
        ),
      ),
    (change) => change.kind === "event" && change.event.name === "media_path.scanned",
  );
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
              <td className="muted">{UNMATCHABLE_SHORT[unmatched.reason]}</td>
            </TableRow>
          ))}
        </tbody>
      </table>
    </section>
  );
}

