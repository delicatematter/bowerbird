import { Segment, Segmented } from "../segmented";
import { type ReactNode, useEffect, useState } from "react";
import { type OperationError, call } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ListHead, PageHead } from "../page-head";
import {
  When,
  Empty,
  ErrorBox,
  Loading,
  NotFound,
  announceChange,
  libraryTab,
  toOperationError,
  useAction,
  useChoices,
  useLoad,
  useMediaPaths,
  ReleaseName,
  withCode,
} from "../common";
import { COMPARE_PATH, COMPARE_SIDE_WORDS } from "../compare";
import { AskDelete } from "../delete";
import type { LiveMessage } from "../live";
import { ONBOARDING_PATH, countedWarnings } from "../onboarding";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { useFocusBack } from "../panel";
import { ProfileSelect } from "../profile-select";
import { pickAtParts } from "../release-pick";
import { isWantable } from "../rematch";
import { Link, navigate, useLocation } from "../router";
import { ScanButton, refusalWords } from "../scan";
import { TableRow } from "../table-row";
import { TitlePick } from "../title-pick";
import { type Names, TrackerName, useNames } from "../tracker-names";
import { trackerPage, useConfigList } from "./Trackers";
import type { Warning, WarningAnswer, WarningDetail, WarningListOutput } from "../types";
import {
  CLIENT_SET_UP,
  DOWNLOAD_CLIENT_NAME,
  MATCH_BY_HAND_LABEL,
  METADATA_SOURCE_LABEL,
  ALLOWED_EMAILS,
  PASSWORD_ENABLED,
  RELEASE_CHOICE_LABEL,
  WARNING_ANSWER_LABEL,
  capitalized,
  episodesLabel,
  nameAndYear,
  partNumbers,
  warningAnswerLabel,
  warningWord,
  shownError,
  countOf,
} from "../words";

const warningsChanged = (change: LiveMessage) =>
  change.kind === "event" && change.event.name.startsWith("warning_");

/** Also what moves a linked `title_want`'s state, while one is shown. */
const shownChanged = (change: LiveMessage, warnings: WarningDetail[]) =>
  warningsChanged(change) ||
  (warnings.some((warning) => warning.title_want) &&
    (change.kind === "event" ? change.event.name !== "feed_gap" : change.kind === "nudge" && change.nudge.name === "job"));

export const WARNINGS_PATH = "/settings/warnings";

/** Open Warnings nobody dismissed: what the header's Warnings entry counts. */
export function useOpenWarnings(): number {
  const { path } = useLocation();
  // Setup reads the Warnings too, to leave one out.
  const limit = path === ONBOARDING_PATH ? 500 : 1;
  const shown = useLoad(
    `warning_list:shown:${limit}`,
    () => call<WarningListOutput>("warning_list", { dismissed: false, limit }),
    warningsChanged,
  );
  return shown.status === "ready" ? countedWarnings(shown.value, path) : 0;
}

/** How many are dismissed; `useOpenWarnings` counts those not dismissed. */
function useDismissedWarnings(): number {
  const aside = useLoad(
    "warning_list:aside",
    () => call<WarningListOutput>("warning_list", { dismissed: true, limit: 1 }),
    warningsChanged,
  );
  return aside.status === "ready" ? aside.value.total : 0;
}

/**
 * Warnings dismissed or restored here leave the list at the click; the stream's Event then
 * re-reads it. A failed call brings them back. `reset` changing drops both.
 */
function useHiddenAtClick<W extends Warning>(items: W[] | undefined, reset?: unknown) {
  const [gone, setGone] = useState<string[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  // Forget it once a re-read drops it, so a Warning raised again shows.
  useEffect(() => {
    if (items) setGone((now) => now.filter((id) => items.some((w) => w.id === id)));
  }, [items]);
  useEffect(() => {
    setGone([]);
    setFailed(undefined);
  }, [reset]);
  const send = (ids: string[], input: Record<string, unknown>) => {
    setGone((now) => [...now, ...ids]);
    setFailed(undefined);
    call("warning_dismiss", input).then(announceChange, (e: unknown) => {
      setGone((now) => now.filter((id) => !ids.includes(id)));
      setFailed(toOperationError(e));
    });
  };
  return { shown: items?.filter((w) => !gone.includes(w.id)) ?? [], send, failed };
}

const PAGE = 50;
const PATH = WARNINGS_PATH;
const DISMISSED = "dismissed";

/** Open Warnings the navigation counts, or with the filter the dismissed ones. */
export function Warnings() {
  const { query } = useLocation();
  const dismissed = query.get("show") === DISMISSED;
  const list = usePagedList<WarningDetail, WarningListOutput>({
    key: `warning_list:${dismissed}`,
    page: PAGE,
    read: (offset, limit) => call<WarningListOutput>("warning_list", { dismissed, offset, limit }),
    rereadOn: shownChanged,
    idOf: (warning) => warning.id,
  });
  const open = useOpenWarnings();
  const aside = useDismissedWarnings();
  const names = useNames();
  const { shown, send, failed } = useHiddenAtClick(list.items, dismissed);
  const filters = [
    { on: !dismissed, label: "Shown", count: open, to: PATH },
    { on: dismissed, label: "Dismissed", count: aside, to: `${PATH}?show=${DISMISSED}` },
  ];
  return (
    <section>
      <PageHead
        title="Warnings"
        tabs={
          <Segmented label="Show">
            {filters.map(({ on, label, count, to }) => (
              <Segment key={label} on={on} count={count} onClick={() => navigate(to)}>
                {label}
              </Segment>
            ))}
          </Segmented>
        }
      />
      <ListHead
        title="Warnings"
        add={
          !dismissed &&
          shown.length > 0 && (
            <button type="button" onClick={() => send(shown.map((w) => w.id), {})}>
              Dismiss all
            </button>
          )
        }
      />
      {failed && <ErrorBox error={failed} />}
      {list.error && <ErrorBox error={list.error} />}
      {!list.items && list.loading && <Loading />}
      {list.items &&
        (shown.length === 0 ? (
          <Empty title={dismissed ? "No dismissed Warnings" : "No Warnings"} />
        ) : (
          <ul className="warnings">
            {grouped(shown).map((group) => {
              const first = group[0] as WarningDetail;
              const about = `${aboutWords(first, names)} ${warningWord(first)}`;
              const control = (members: WarningDetail[], words: string) =>
                dismissed ? (
                  <button
                    type="button"
                    aria-label={`Restore ${words}`}
                    onClick={() => members.forEach((one) => send([one.id], { warning_id: one.id, undo: true }))}
                  >
                    Restore
                  </button>
                ) : (
                  <button
                    type="button"
                    className="dismiss"
                    title="Dismiss"
                    aria-label={`Dismiss ${words}`}
                    onClick={() => members.forEach((one) => send([one.id], { warning_id: one.id }))}
                  >
                    ×
                  </button>
                );
              return group.length === 1 ? (
                <WarningItem key={first.id} warning={first} control={control(group, about)} />
              ) : (
                <WarningGroup
                  key={first.id}
                  warnings={group}
                  control={control(group, about)}
                  rowControl={(one) => control([one], `${aboutWords(one, names)} ${warningWord(one)}`)}
                />
              );
            })}
          </ul>
        ))}
      {shown.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

/** What a Warning is about, by name, linked to its page: a Title, Metadata source, Tracker or Media path. */
export function WarningSubject({ warning }: { warning: Warning }) {
  const trackers = useConfigList("tracker");
  const { title } = warning;
  if (title) {
    return <Link to={`/titles/${title.id}`}>{titleWords(warning)}</Link>;
  }
  if (warning.metadata_source) {
    return <Link to="/settings/metadata">{METADATA_SOURCE_LABEL[warning.metadata_source]}</Link>;
  }
  if (warning.indexer_id) {
    const saved = trackers.status === "ready" && !!trackers.value.kinds[0]?.items.some((item) => item.id === warning.indexer_id);
    return (
      <Link to={saved ? trackerPage(warning.indexer_id) : "/settings/trackers"}>
        <TrackerName id={warning.indexer_id} />
      </Link>
    );
  }
  if (warning.kind === "client_unavailable") return <Link to="/settings/downloads">{DOWNLOAD_CLIENT_NAME}</Link>;
  if (warning.kind === "history_unreadable") return <Link to={COMPARE_PATH}>{historySource(warning)}</Link>;
  if (warning.kind === "unknown_key") return <code>{warning.reason}</code>;
  if (warning.kind === "no_media_path") return <Link to="/settings/storage">{unplacedWords(warning)}</Link>;
  if (warning.kind === "metadata_expired") return <Link to="/settings/metadata">{EXPIRED_SUBJECT}</Link>;
  if (warning.kind === "password_sign_in") {
    return (
      <Link to={`/settings/account?key=${PASSWORD_ENABLED}`}>{PASSWORD_SIGN_IN}</Link>
    );
  }
  if (warning.kind === "oidc_allows_no_one") return <Link to={`/settings/account?key=${ALLOWED_EMAILS}`}>{OIDC_SIGN_IN}</Link>;
  if (warning.kind === "not_imported") return <Link to={IMPORT_TAB}>{notImportedWords(warning)}</Link>;
  return <Link to={libraryTab(warning.media_path_id ?? "")}>{warning.media_path_id}</Link>;
}

/** An `oidc_allows_no_one`'s subject. */
const OIDC_SIGN_IN = "OIDC sign-in";

/** A `password_sign_in`'s subject: the switch it is about, in words. */
const PASSWORD_SIGN_IN = "Password sign-in";

/** A first scan of a large Library leaves thousands not imported. */
const PATHS_SHOWN = 20;

const IMPORT_TAB = "/?unmatched";

/** A `not_imported`'s subject: how many paths wait. */
const notImportedWords = (warning: Warning) => countOf(warning.paths.length, "path");

/** A `metadata_expired`'s subject: the Titles' stored metadata, named in its `titles`. */
const EXPIRED_SUBJECT = "Metadata";

/** A `history_unreadable`'s source, named in its `reason`: "Sonarr". */
function historySource(warning: Warning): string {
  const source = warning.reason;
  return source === "sonarr" || source === "radarr" ? COMPARE_SIDE_WORDS[source] : "";
}

/** A `no_media_path`'s cause, "films" or "shows", as a subject: "Films". */
function unplacedWords(warning: Warning): string {
  return capitalized(warning.reason ?? "");
}

/** A Media path's path as Config gives it now. */
function useMediaPathPath(mediaPathId: string): string | undefined {
  const media_paths = useMediaPaths();
  return media_paths.status === "ready" ? media_paths.value.media_paths.find((media_path) => media_path.media_path_id === mediaPathId)?.path : undefined;
}

function MediaPathPath({ mediaPathId }: { mediaPathId: string }) {
  const path = useMediaPathPath(mediaPathId);
  if (!path) return null;
  return (
    <>
      <dt>Path</dt>
      <dd>
        <code>{path}</code>
      </dd>
    </>
  );
}

/** A refusal in the Library head's words while the Media path keeps it; the Warning's own reason otherwise. */
function RefusalReason({ mediaPathId, reason }: { mediaPathId: string; reason: string }) {
  const media_paths = useMediaPaths();
  const refused = media_paths.status === "ready" ? media_paths.value.media_paths.find((media_path) => media_path.media_path_id === mediaPathId)?.refused : undefined;
  return <>{refused ? refusalWords(refused) : reason}</>;
}

export function WarningPill({ warning }: { warning: Warning }) {
  return <span className="pill pill-trouble">{warningWord(warning)}</span>;
}

/** One Warning and its answers; `control` (dismiss or restore) takes the place of its Dismissed pill. */
export function WarningItem({ warning, compact, control }: { warning: WarningDetail; compact?: boolean; control?: ReactNode }) {
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <li className="panel warning">
      <div className="panel-head">
        <h2>
          {!compact && (
            <>
              <WarningSubject warning={warning} />{" "}
            </>
          )}
          <WarningPill warning={warning} />
        </h2>
        {control ?? (warning.dismissed && <span className="pill">Dismissed</span>)}
      </div>
      <dl className="facts">
        {warning.media_path_id && <MediaPathPath mediaPathId={warning.media_path_id} />}
        {episodes && (
          <>
            <dt>Episodes</dt>
            <dd>{episodes}</dd>
          </>
        )}
        {warning.paths.length > 0 && (
          <>
            <dt>{warning.paths.length === 1 && pathsHead(warning) === "Paths" ? "Path" : pathsHead(warning)}</dt>
            <dd className="lines">
              {warning.paths.slice(0, PATHS_SHOWN).map((path) => (
                <code key={path}>{path}</code>
              ))}
              {warning.paths.length > PATHS_SHOWN && <span className="tone-info">{warning.paths.length - PATHS_SHOWN} more</span>}
            </dd>
          </>
        )}
        {warning.titles && warning.titles.length > 0 && (
          <>
            <dt>{warning.kind === "not_merged" ? "Same as" : "Titles"}</dt>
            <dd>
              {warning.titles.map((title, at) => (
                <span key={title.id}>
                  {at > 0 && ", "}
                  <Link to={`/titles/${title.id}`}>{title.name}</Link>
                </span>
              ))}
            </dd>
          </>
        )}
        {warning.release_name && (
          <>
            <dt>Release</dt>
            <dd>
              <ReleaseName name={warning.release_name} />
            </dd>
          </>
        )}
        {hasReason(warning) && (
          <>
            <dt>{warning.kind === "no_match" ? "Tried" : "Reason"}</dt>
            <dd>
              <ReasonValue warning={warning} />
            </dd>
          </>
        )}
        <dt>Raised</dt>
        <dd>
          <When at={warning.raised_at} />
        </dd>
      </dl>
      <WarningAnswers warning={warning} />
    </li>
  );
}

const hasReason = (warning: Warning) => !!warning.reason && !["no_media_path", "unknown_key"].includes(warning.kind);

function ReasonValue({ warning }: { warning: Warning }) {
  const reason = warning.reason ?? "";
  if (warning.kind === "scan_refused" && warning.media_path_id) return <RefusalReason mediaPathId={warning.media_path_id} reason={reason} />;
  return <>{warning.kind === "relay_too_old" ? withCode(reason) : shownError(reason)}</>;
}

/** Warnings of one kind about one Title, or about Media paths, share a card, in the list's order. */
function grouped(warnings: WarningDetail[]): WarningDetail[][] {
  const groups = new Map<string, WarningDetail[]>();
  for (const warning of warnings) {
    const key = warning.title
      ? `${warning.kind}:${warning.title.id}`
      : warning.media_path_id
        ? `${warning.kind}:media_paths`
        : warning.id;
    groups.set(key, [...(groups.get(key) ?? []), warning]);
  }
  return [...groups.values()];
}

/** One card for a Title's Warnings of one kind: a row each, its answers in the row, an open answer under it. */
function WarningGroup({ warnings, control, rowControl }: { warnings: WarningDetail[]; control: ReactNode; rowControl: (warning: WarningDetail) => ReactNode }) {
  const first = warnings[0] as WarningDetail;
  const columns = {
    mediaPath: !first.title && !!first.media_path_id,
    episodes: warnings.some((one) => one.parts.length > 0),
    paths: warnings.some((one) => one.paths.length > 0),
    reason: warnings.some(hasReason),
  };
  // Media path takes two columns: its name and its path.
  const span = 2 + Object.values(columns).filter(Boolean).length + (columns.mediaPath ? 1 : 0);
  return (
    <li className="panel warning">
      <div className="panel-head">
        <h2>
          {columns.mediaPath ? <Link to="/settings/storage">Media paths</Link> : <WarningSubject warning={first} />} <WarningPill warning={first} />
        </h2>
        {control}
      </div>
      <table>
        <thead>
          <TableRow rowStyle="head">
            {columns.mediaPath && (
              <>
                <th>Media path</th>
                <th>Path</th>
              </>
            )}
            {columns.episodes && <th>Episodes</th>}
            {columns.paths && <th>{pathsHead(first)}</th>}
            {columns.reason && <th>{first.kind === "no_match" ? "Tried" : "Reason"}</th>}
            <th>Raised</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          {warnings.map((warning) => (
            <WarningRow key={warning.id} warning={warning} columns={columns} span={span} control={rowControl(warning)} />
          ))}
        </tbody>
      </table>
    </li>
  );
}

type GroupColumns = { mediaPath: boolean; episodes: boolean; paths: boolean; reason: boolean };

function WarningRow({ warning, columns, span, control }: { warning: WarningDetail; columns: GroupColumns; span: number; control: ReactNode }) {
  const answers = useAnswers(warning);
  return (
    <>
      <TableRow rowStyle="plain">
        {columns.mediaPath && <MediaPathCells warning={warning} />}
        {columns.episodes && <td className="nowrap">{episodesLabel(partNumbers(warning.parts))}</td>}
        {columns.paths && (
          <td className="lines">
            {warning.paths.map((path) => (
              <code key={path}>{path}</code>
            ))}
          </td>
        )}
        {columns.reason && <td>{hasReason(warning) && <ReasonValue warning={warning} />}</td>}
        <td className="nowrap">
          <When at={warning.raised_at} />
        </td>
        <td className="warning-row-actions">
          {answers && !answers.panel && answers.buttons}
          {control}
        </td>
      </TableRow>
      {answers && (answers.panel || answers.error) && (
        <TableRow rowStyle="more">
          <td colSpan={span}>
            {answers.panel}
            {answers.error}
          </td>
        </TableRow>
      )}
    </>
  );
}

function MediaPathCells({ warning }: { warning: Warning }) {
  const path = useMediaPathPath(warning.media_path_id ?? "");
  return (
    <>
      <td>
        <WarningSubject warning={warning} />
      </td>
      <td>{path && <code>{path}</code>}</td>
    </>
  );
}

function pathsHead(warning: Warning): string {
  if (warning.kind === "videos_beside") return "Videos";
  return warning.kind === "file_incomplete" || warning.kind === "file_longer" ? "File" : "Paths";
}

/** Where a Warning with no answer of its own is fixed, as a button. */
function nextStep(warning: Warning): { label: string; to: string } | undefined {
  if (warning.kind === "client_unavailable" && warning.client === "off") return { label: CLIENT_SET_UP, to: "/settings/downloads" };
  if (warning.kind === "not_imported") return { label: "Import", to: IMPORT_TAB };
  if (warning.kind === "password_sign_in") return { label: "Turn off", to: `/settings/account?key=${PASSWORD_ENABLED}` };
  if (warning.kind === "oidc_allows_no_one") return { label: "Set allowed emails or domains", to: `/settings/account?key=${ALLOWED_EMAILS}` };
  return undefined;
}

/** A Warning's answers in a card; `useAnswers` draws them. */
function WarningAnswers({ warning }: { warning: WarningDetail }) {
  const answers = useAnswers(warning);
  if (!answers) return null;
  return (
    <div className={answers.open ? "warning-answers open" : "warning-answers"}>
      {answers.panel ?? answers.buttons}
      {answers.error}
    </div>
  );
}

/**
 * A Warning's answers, the same wherever it shows: its buttons, or in their place the panel an
 * answer opens. One sent shows at once; the list drops the Warning when the server agrees.
 */
function useAnswers(warning: WarningDetail) {
  const action = useAction();
  const [sent, setSent] = useState<WarningAnswer>();
  // Wanting a gone file again on a Title only a scan adopted asks for a Profile; an incomplete one takes the asker's.
  const [choosing, setChoosing] = useState(false);
  const want = warning.title_want;
  const needsProfile = warning.kind === "file_gone" && !want && warning.title?.profile_id == null;
  const answer = (choice: WarningAnswer, profile_id?: string) => {
    if (choice === "want" && needsProfile && !profile_id) {
      setChoosing(true);
      return;
    }
    setSent(choice);
    action.run(
      () => call("warning_answer", { warning_id: warning.id, answer: choice, profile_id }),
      () => setChoosing(false),
    );
  };
  const [picking, setPicking] = useState(false);
  const refusedPath = warning.kind === "scan_refused" ? warning.media_path_id : undefined;
  const pickable = warning.kind === "file_incomplete" && warning.title && isWantable(warning.title) ? warning.title : undefined;
  // Failed: the answers come back, with the error beside them. One the Warning no longer takes was settled.
  const answered = action.error || !sent || !warning.answers.includes(sent) ? undefined : sent;
  const unmatched = warning.kind === "no_match" ? warning.title?.id : undefined;
  const next = nextStep(warning);
  if (warning.answers.length === 0 && !refusedPath && !pickable && !unmatched && !next) return undefined;
  const episodes = episodesLabel(partNumbers(warning.parts));
  const film = warning.title?.kind === "film" ? warning.title : undefined;
  const panel = answered ? (
    <p className="muted">{warningAnswerLabel(warning.kind, answered)}…</p>
  ) : picking && pickable ? (
    <TitlePick title={pickable} parts={warning.parts} at={pickAtParts(warning.parts)} onClose={() => setPicking(false)} />
  ) : choosing ? (
    <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
  ) : undefined;
  return {
    open: choosing || picking || !!action.error,
    panel,
    error: action.error && <ErrorBox error={action.error} />,
    buttons: (
      <div className="actions">
        {warning.answers.map((choice) => {
          const AnswerButton = choice === "cancel" ? ButtonSecondary : ButtonPrimary;
          return choice === "remove" ? (
            <AskDelete
              key={choice}
              word="Remove"
              what={film ? nameAndYear(film.name, film.year) : episodes || "these episodes"}
              onDelete={() => call("warning_answer", { warning_id: warning.id, answer: choice }).then(() => setSent(choice))}
              button={(ask) => (
                <button type="button" disabled={action.pending} onClick={ask}>
                  {WARNING_ANSWER_LABEL.remove}…
                </button>
              )}
            >
              {film ? want && <p>Its Want canceled</p> : <p>With nothing else on disk, the show goes.</p>}
            </AskDelete>
          ) : (
            <AnswerButton key={choice} disabled={action.pending} onClick={() => answer(choice)}>
              {warningAnswerLabel(warning.kind, choice)}
            </AnswerButton>
          );
        })}
        {refusedPath && <ScanButton mediaPath={refusedPath} />}
        {unmatched && (
          <Link className="button" to={`/titles/${unmatched}`}>
            {MATCH_BY_HAND_LABEL}
          </Link>
        )}
        {pickable && (
          <button type="button" onClick={() => setPicking(true)}>
            {RELEASE_CHOICE_LABEL.pick}
          </button>
        )}
        {next && (
          <Link className="button" to={next.to}>
            {next.label}
          </Link>
        )}
      </div>
    ),
  };
}

/** `want` on a `file_incomplete`, beside its file on the Title page. */
export function WantFileAgain({ warning, about }: { warning: Warning; about?: string }) {
  const action = useAction();
  return (
    <>
      <button
        type="button"
        aria-label={about && `${WARNING_ANSWER_LABEL.want} ${about}`}
        disabled={action.pending}
        onClick={() => action.run(() => call("warning_answer", { warning_id: warning.id, answer: "want" }))}
      >
        {WARNING_ANSWER_LABEL.want}
      </button>
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** Each Part whose file never finished, to the `file_incomplete` that takes `want` for it. */
export function wantableAgain(warnings: Warning[] | undefined): Map<string, Warning> {
  const again = new Map<string, Warning>();
  for (const warning of warnings ?? []) {
    if (warning.answers.includes("want")) for (const part of warning.parts) again.set(part.id, warning);
  }
  return again;
}

function ProfilePick({ onPick, onCancel }: { onPick: (profileId: string) => void; onCancel: () => void }) {
  const choices = useChoices();
  const [picked, setPicked] = useState<string>();
  const panel = useFocusBack<HTMLDivElement>();
  const chosen = choices.status === "ready" ? (picked ?? choices.value.new_want_profile_id) : undefined;
  // One root through loading, so `useFocusBack` finds the panel's parent: no early returns.
  return (
    <div ref={panel} className="profile-pick">
      {choices.status === "loading" && <Loading />}
      {choices.status === "failed" && <ErrorBox error={choices.error} />}
      {chosen !== undefined && (
        <>
          <ProfileSelect value={chosen} onChange={setPicked} />
          <div className="actions">
            <ButtonPrimary onClick={() => onPick(chosen)}>
              {WARNING_ANSWER_LABEL.want}
            </ButtonPrimary>
            <button type="button" onClick={onCancel}>
              Back
            </button>
          </div>
        </>
      )}
    </div>
  );
}

/** One Warning's own page, where it is answered as in the list. */
export function WarningPage({ warningId }: { warningId: string }) {
  const loaded = useLoad(
    `warning_get:${warningId}`,
    () => call<WarningDetail>("warning_get", { warning_id: warningId }),
    (change, warning) => shownChanged(change, [warning]),
  );
  // warning_get cannot tell a closed Warning from one that never was.
  if (loaded.status === "failed" && loaded.error.kind === "not_found") return <NotFound back={{ to: WARNINGS_PATH, label: "Warnings" }} />;
  return (
    <section>
      <PageHead title="Warning" />
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && (
        <ul className="warnings">
          <WarningItem warning={loaded.value} />
        </ul>
      )}
    </section>
  );
}

/** "Heat (1995)". */
function titleWords(warning: Warning): string {
  const { title } = warning;
  if (!title) return "";
  return nameAndYear(title.name, title.year);
}

/** The subject in words: "Severance (2022) S01E02", "TMDB", a Tracker or a Media path. */
function aboutWords(warning: Warning, names: Names): string {
  if (warning.title) return [titleWords(warning), episodesLabel(partNumbers(warning.parts))].filter(Boolean).join(" ");
  if (warning.metadata_source) return METADATA_SOURCE_LABEL[warning.metadata_source];
  if (warning.kind === "client_unavailable") return DOWNLOAD_CLIENT_NAME;
  if (warning.kind === "history_unreadable") return historySource(warning);
  if (warning.kind === "unknown_key") return warning.reason ?? "";
  if (warning.kind === "no_media_path") return unplacedWords(warning);
  if (warning.kind === "metadata_expired") return EXPIRED_SUBJECT;
  if (warning.kind === "not_imported") return notImportedWords(warning);
  if (warning.kind === "password_sign_in") return PASSWORD_SIGN_IN;
  if (warning.kind === "oidc_allows_no_one") return OIDC_SIGN_IN;
  if (warning.indexer_id) return names.tracker(warning.indexer_id);
  return warning.media_path_id ?? "";
}
