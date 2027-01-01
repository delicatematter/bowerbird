import { automationPage } from "../automations";
import { Segment, Segmented } from "../segmented";
import { type ReactNode, useEffect, useState } from "react";
import { type OperationError, call } from "../api";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { PageHead } from "../page-head";
import {
  When,
  Empty,
  ErrorBox,
  Loading,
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
import { NotFound } from "../not-found";
import { COMPARE_PATH, COMPARE_SOURCE_WORDS } from "../compare";
import { deleteOf } from "../confirm";
import type { LiveMessage } from "../live";
import { MoreOnScroll, usePagedList } from "../paged-list";
import { Help } from "../help";
import type { Off } from "../want-actions";
import { useFocusBack } from "../panel";
import { ProfileSelect } from "../profile-select";
import { pickAtParts } from "../release-pick";
import { isWantable } from "../rematch";
import { Link, navigate, useLocation } from "../router";
import { ScanButton, refusalWords } from "../scan";
import { ColumnTable, type Columns, WHEN_WIDTH } from "../columns";
import { TableRow } from "../table-row";
import { TitlePick } from "../title-pick";
import { useClientName } from "../settings";
import { type Names, TrackerName, useNames } from "../tracker-names";
import { homeOf } from "./SettingsBlocks";
import { ADAPTERS_LIST, trackerPage, useConfigList } from "./Trackers";
import { fieldDiff } from "../diff";
import { Diff } from "../diff-view";
import { adapterPage } from "./AdapterPage";
import type { SystemInfoOutput, Warning, WarningAnswer, WarningDetail, WarningItem as AboutItem, WarningKind, WarningListOutput } from "../types";
import {
  FILES_COPIED,
  CLIENT_SET_UP,
  MATCH_BY_HAND_LABEL,
  METADATA_SOURCE_LABEL,
  ALLOWED_EMAILS,
  PASSWORD_ENABLED,
  RELEASE_CHOICE_LABEL,
  WARNING_ANSWER_LABEL,
  capitalized,
  configItemWords,
  episodesLabel,
  nameAndYear,
  neededWords,
  partNumbers,
  warningAnswerLabel,
  warningWord,
  sizesFound,
  WARNING_FOUND_LABEL,
  countOf,
  warningReason,
  failedAutomation,
  isAutomations,
} from "../words";

const warningsChanged = (change: LiveMessage) =>
  change.kind === "event" && change.event.name.startsWith("warning.");

/** Also what moves a linked `title_want`'s state, while one is shown. */
const shownChanged = (change: LiveMessage, warnings: WarningDetail[]) =>
  warningsChanged(change) ||
  (warnings.some((warning) => warning.title_want) &&
    (change.kind === "event" || (change.kind === "nudge" && change.nudge.name === "job")));

export const WARNINGS_PATH = "/settings/warnings";

/** Open Warnings nobody dismissed: what the header's Warnings entry counts. */
export function useOpenWarnings(): number {
  const shown = useLoad(
    "warning_list:shown",
    () => call<WarningListOutput>("warning_list", { dismissed: false, limit: 1 }),
    warningsChanged,
  );
  return shown.status === "ready" ? shown.value.total : 0;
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

/** Keep yours is the Dismiss of an update's conflict. */
const canDismiss = (warning: Warning) => warning.kind !== "update_conflict";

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
  const clientName = useClientName();
  const { shown, send, failed } = useHiddenAtClick(list.items, dismissed);
  const filters = [
    { on: !dismissed, label: "Shown", count: open, to: PATH },
    { on: dismissed, label: "Dismissed", count: aside, to: `${PATH}?show=${DISMISSED}` },
  ];
  return (
    <section>
      <PageHead
        title="Warnings"
        actions={
          !dismissed &&
          shown.length > 0 && (
            <button type="button" onClick={() => send(shown.map((w) => w.id), {})}>
              Dismiss all
            </button>
          )
        }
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
      {failed && <ErrorBox error={failed} />}
      {list.error && <ErrorBox error={list.error} />}
      {!list.items && list.loading && <Loading />}
      {list.items &&
        (shown.length === 0 ? (
          <Empty title={dismissed ? "No dismissed warnings" : "No warnings"} />
        ) : (
          <ColumnTable columns={WARNING_COLUMNS} className="stack">
            <thead>
              <TableRow rowStyle="head">
                <th>About</th>
                <th>Warning</th>
                <th>Found</th>
                <th>Raised</th>
                <th />
              </TableRow>
            </thead>
            <tbody>
              {shown.map((one) => {
                const words = `${aboutWords(one, names, clientName)} ${warningWord(one)}`;
                return (
                  <WarningLine
                    key={one.id}
                    warning={one}
                    control={
                      dismissed ? (
                        <button type="button" aria-label={`Restore ${words}`} onClick={() => send([one.id], { warning_id: one.id, undo: true })}>
                          Restore
                        </button>
                      ) : (
                        canDismiss(one) && (
                          <button type="button" aria-label={`Dismiss ${words}`} onClick={() => send([one.id], { warning_id: one.id })}>
                            Dismiss
                          </button>
                        )
                      )
                    }
                  />
                );
              })}
            </tbody>
          </ColumnTable>
        ))}
      {shown.length > 0 && <MoreOnScroll list={list.scroll} />}
    </section>
  );
}

const WARNING_COLUMNS: Columns = { name: "warnings", widths: ["20%", "206px", null, WHEN_WIDTH, "292px"], narrow: ["20%", "27%", null, "17%", "19%"] };

/** A Warning in one line: what it is about, what was found, and its answer at the end of the row. */
function WarningLine({ warning, control }: { warning: WarningDetail; control: ReactNode }) {
  const answers = useAnswers(warning);
  const episodes = episodesLabel(partNumbers(warning.parts));
  return (
    <>
      <TableRow rowStyle="plain" opens={!["unknown_key", "newer_file"].includes(warning.kind)}>
        <td className="row-name" title={warning.paths.join("\n") || undefined}>
          <WarningSubject warning={warning} />
          {episodes && <span className="muted"> {episodes}</span>}
        </td>
        <td data-label="Warning">
          <WarningPill warning={warning} />
          {warning.kind === "parts_unlisted" && <Help tip="warning.parts_unlisted" about={warningWord(warning)} />}
        </td>
        <td data-label="Found">
          <Found warning={warning} />
        </td>
        <td className="muted nowrap" data-label="Raised">
          <When at={warning.raised_at} />
        </td>
        <td>
          <div className="warning-row-actions">
            {answers && !answers.panel && answers.buttons}
            {control}
          </div>
        </td>
      </TableRow>
      {(warning.item?.field || answers?.panel || answers?.error) && (
        <TableRow rowStyle="more">
          <td colSpan={5}>
            <ConflictDiff warning={warning} />
            {answers?.panel}
            {answers?.error}
          </td>
        </TableRow>
      )}
    </>
  );
}

/** What an `update_conflict` asks about: your value gone and the shipped one come, as Use ours would do. */
function ConflictDiff({ warning: { item, yours, ours } }: { warning: WarningDetail }) {
  const info = useLoad("system_info", () => call<SystemInfoOutput>("system_info", {}));
  if (!item?.field) return null;
  const version = info.status === "ready" ? ` ${info.value.version}` : "";
  return <Diff blocks={fieldDiff(item.field, yours, ours)} sides={{ "−": "Yours, in use now", "+": `Ours, from Bowerbird${version}` }} />;
}

/** Files or folders named in Found; the About column and the Warning's own page give the rest. */
const NAMES_SHOWN = 3;

/** Its reason, else the Titles, the Release or the files it names, else its kind's fixed words. */
function Found({ warning }: { warning: WarningDetail }) {
  if (hasReason(warning))
    return (
      <div className="cell-lines">
        {warning.kind === "no_match" && "Tried "}
        <ReasonValue warning={warning} />
      </div>
    );
  if (warning.kind === "files_copied")
    return (
      <>
        {FILES_COPIED}
        <Help tip="storage.copies" about={FILES_COPIED} />
      </>
    );
  if (warning.titles && warning.titles.length > 0)
    return (
      <>
        {warning.kind === "not_merged" && "Same as "}
        {warning.titles.map((title, at) => (
          <span key={title.id}>
            {at > 0 && ", "}
            <Link to={`/titles/${title.id}`}>{title.name}</Link>
          </span>
        ))}
      </>
    );
  if (warning.release_name) return <ReleaseName name={warning.release_name} />;
  if (warning.paths.length === 0) return <>{WARNING_FOUND_LABEL[warning.kind]}</>;
  return (
    <div className="cell-lines">
      {warning.paths.slice(0, NAMES_SHOWN).map((path) => (
        // Its Title names the folder; the whole path is the row's `title`.
        <div key={path}>
          <ReleaseName name={warning.title ? path.slice(path.lastIndexOf("/") + 1) : path} />
        </div>
      ))}
      {warning.paths.length > NAMES_SHOWN && <span className="tone-info">and more</span>}
    </div>
  );
}

/** What a Warning is about, by name, linked to its page: a Title, Metadata source, Tracker or Media path. */
export function WarningSubject({ warning }: { warning: Warning }) {
  const clientName = useClientName();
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
  if (["client_unavailable", "hardlink_refused"].includes(warning.kind)) return <Link to="/settings/downloads">{clientName}</Link>;
  if (warning.kind === "history_unreadable") return <Link to={COMPARE_PATH}>{historySource(warning)}</Link>;
  if (isAutomations(warning.kind)) return <Link to={automationPage(warning.reason ?? "")}>{failedAutomation(warning.message).name}</Link>;
  if (warning.kind === "unknown_key") return <code>{warning.reason}</code>;
  if (warning.item) return <Link to={itemPage(warning.item, warning.kind === "item_off")}>{itemWords(warning.item)}</Link>;
  if (warning.kind === "newer_file") return <code>{warning.reason}</code>;
  if (warning.kind === "no_media_path") return <Link to="/settings/storage">{unplacedWords(warning)}</Link>;
  if (warning.kind === "metadata_expired") return <Link to="/settings/metadata">{EXPIRED_SUBJECT}</Link>;
  if (warning.kind === "password_sign_in") {
    return (
      <Link to={`/settings/account?key=${PASSWORD_ENABLED}`}>{PASSWORD_SIGN_IN}</Link>
    );
  }
  if (warning.kind === "provider_allows_no_one") return <Link to={`/settings/account?key=${ALLOWED_EMAILS}`}>{PROVIDER_SIGN_IN}</Link>;
  if (isCertificates(warning.kind)) return <Link to={settingPage("server.custom_certificate.enabled")}>{CUSTOM_CERTIFICATE}</Link>;
  if (warning.kind === "setting_needed") return <Link to={settingPage(warning.reason ?? "")}>{neededWords(warning)}</Link>;
  if (warning.kind === "files_copied") return <Link to="/settings/storage">{warning.paths.join(", ")}</Link>;
  if (warning.kind === "not_imported") return <Link to={IMPORT_TAB}>{notImportedWords(warning)}</Link>;
  return <Link to={libraryTab(warning.media_path_id ?? "")}>{warning.media_path_id}</Link>;
}

/** Where a Config item is edited. An Adapter that is off has no page. */
function itemPage({ kind, id }: AboutItem, off: boolean): string {
  if (kind === "adapter") return off ? ADAPTERS_LIST : adapterPage(id);
  if (kind === "tracker") return trackerPage(id);
  if (kind === "automation") return automationPage(id);
  return kind === "profile" ? "/settings/tuner" : "/settings/connections";
}

const itemWords = ({ kind, id, name }: AboutItem) => capitalized(configItemWords(kind, id, name));

/** The page `key` is set on, at that setting. */
const settingPage = (key: string) => `/settings/${homeOf(key) ?? "advanced"}?key=${key}`;

/** Whether a Warning is about the custom certificate's files. */
const isCertificates = (kind: WarningKind) => kind === "certificate_failed" || kind === "certificate_ending";
const CUSTOM_CERTIFICATE = "Custom certificate";

/** An `provider_allows_no_one`'s subject. */
const PROVIDER_SIGN_IN = "Sign-in provider";

/** A `password_sign_in`'s subject: the switch it is about, in words. */
const PASSWORD_SIGN_IN = "Password sign-in";

/** A first scan of a large Library leaves thousands not imported. */
const PATHS_SHOWN = 20;

const IMPORT_TAB = "/?unmatched";

/** A `not_imported`'s subject: how many paths wait. */
const notImportedWords = (warning: Warning) => countOf(warning.paths.length, "file or folder", "files and folders");

/** A `metadata_expired`'s subject: the Titles' stored metadata, named in its `titles`. */
const EXPIRED_SUBJECT = "Metadata";

/** A `history_unreadable`'s source, named in its `reason`: "Sonarr". */
function historySource(warning: Warning): string {
  const source = warning.reason;
  return source === "sonarr" || source === "radarr" ? COMPARE_SOURCE_WORDS[source] : "";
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
  return <>{refused ? refusalWords(refused) : capitalized(reason)}</>;
}

export function WarningPill({ warning }: { warning: Warning }) {
  return <span className="pill pill-trouble">{warningWord(warning)}</span>;
}

/** One Warning, whole, on its own page, whose head says what it is about. */
export function WarningItem({ warning }: { warning: WarningDetail }) {
  const episodes = episodesLabel(partNumbers(warning.parts));
  // Answered, it is closed and has no page.
  const answers = useAnswers(warning, () => navigate(WARNINGS_PATH));
  const { pending, error, run } = useAction();
  return (
    <li className="panel warning">
      <div className="panel-head">
        <h2>
          <WarningPill warning={warning} />
        </h2>
        <div className="warning-row-actions">
          {warning.dismissed && <span className="pill">Dismissed</span>}
          {answers && !answers.panel && answers.buttons}
          {canDismiss(warning) && (
            <button type="button" disabled={pending} onClick={() => void run(() => call("warning_dismiss", { warning_id: warning.id, undo: !!warning.dismissed }))}>
              {warning.dismissed ? "Restore" : "Dismiss"}
            </button>
          )}
        </div>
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
              {warning.paths.length > PATHS_SHOWN && <span className="tone-info">and more</span>}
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
            <dt>{warning.kind === "no_match" ? "Tried" : ["file_incomplete", "file_longer", "update_conflict", "item_off"].includes(warning.kind) ? "Found" : "Reason"}</dt>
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
      <ConflictDiff warning={warning} />
      {answers?.panel}
      {answers?.error}
      {error && <ErrorBox error={error} />}
    </li>
  );
}

/** The Bowerbird a `newer_file` is from, as its message ends. The pill says it all when that one is not known. */
const writtenBy = (warning: Warning) => warning.message.split(" is from ")[1]?.replace("a newer Bowerbird", "");

// The pill of a client that is off, or of one that refused the password, says it whole.
const hasReason = (warning: Warning) => (warning.kind === "newer_file" ? !!writtenBy(warning) : !!warning.reason) && !["no_media_path", "unknown_key", "setting_needed"].includes(warning.kind) && warning.client !== "off" && warningReason(warning) !== warningWord(warning);

function ReasonValue({ warning }: { warning: Warning }) {
  const reason = warning.reason ?? "";
  if (warning.kind === "scan_refused" && warning.media_path_id) return <RefusalReason mediaPathId={warning.media_path_id} reason={reason} />;
  // A file's name and a field's key stay as they are.
  if (warning.kind === "newer_file") return <>{writtenBy(warning)}</>;
  if (warning.kind === "item_off") return <>{warningReason(warning)}</>;
  return <>{warning.kind === "relay_too_old" ? withCode(capitalized(reason)) : capitalized(sizesFound(warningReason(warning)))}</>;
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
  if (warning.kind === "provider_allows_no_one") return { label: "Set allowed emails or domains", to: `/settings/account?key=${ALLOWED_EMAILS}` };
  if (warning.kind === "setting_needed") return { label: "Set", to: settingPage(warning.reason ?? "") };
  return undefined;
}

const NEWEST_RELEASE = "https://github.com/DelicateMatter/bowerbird/releases/latest";

/**
 * A Warning's answers, the same wherever it shows: its buttons, or in their place the panel an
 * answer opens. One sent shows at once; the list drops the Warning when the server agrees.
 */
function useAnswers(warning: WarningDetail, onAnswered?: () => void) {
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
      () => {
        setChoosing(false);
        onAnswered?.();
      },
    );
  };
  const [picking, setPicking] = useState(false);
  const [taken, setTaken] = useState<string>();
  const refusedPath = warning.kind === "scan_refused" ? warning.media_path_id : undefined;
  const pickable = warning.kind === "file_incomplete" && warning.title && isWantable(warning.title) ? warning.title : undefined;
  // Failed: the answers come back, with the error beside them. One the Warning no longer takes was settled.
  const answered = action.error || !sent || !warning.answers.includes(sent) ? undefined : sent;
  const unmatched = warning.kind === "no_match" ? warning.title?.id : undefined;
  const next = nextStep(warning);
  const newerFile = warning.kind === "newer_file";
  if (warning.answers.length === 0 && !refusedPath && !pickable && !unmatched && !next && !newerFile) return undefined;
  const episodes = episodesLabel(partNumbers(warning.parts));
  const film = warning.title?.kind === "film" ? warning.title : undefined;
  const panel = answered ? (
    <p className="muted">{warningAnswerLabel(warning.kind, answered)}…</p>
  ) : taken ? (
    <p className="muted">{taken}</p>
  ) : picking && pickable ? (
    <TitlePick title={pickable} parts={warning.parts} at={pickAtParts(warning.parts)} onClose={() => setPicking(false)} onTaken={setTaken} />
  ) : choosing ? (
    <ProfilePick onPick={(id) => answer("want", id)} onCancel={() => setChoosing(false)} />
  ) : undefined;
  return {
    panel,
    error: action.error && <ErrorBox error={action.error} />,
    buttons: (
      <div className="actions">
        {warning.answers.map((choice) => {
          const AnswerButton = choice === "cancel" ? ButtonSecondary : ButtonPrimary;
          return choice === "remove" ? (
            <ButtonSecondary
              key={choice}
              disabled={action.pending}
              confirm={{
                ...deleteOf(film ? nameAndYear(film.name, film.year) : episodes || "these episodes", "Remove"),
                text: film ? want && "Its want is canceled" : "If nothing else is on disk, the show is removed too.",
              }}
              onClick={() => call("warning_answer", { warning_id: warning.id, answer: choice }).then(() => (setSent(choice), onAnswered?.()))}
            >
              {WARNING_ANSWER_LABEL.remove}…
            </ButtonSecondary>
          ) : (
            <AnswerButton key={choice} disabled={action.pending} onClick={() => answer(choice)}>
              {warningAnswerLabel(warning.kind, choice)}
            </AnswerButton>
          );
        })}
        {refusedPath && <ScanButton mediaPath={refusedPath} answers />}
        {unmatched && (
          <Link className="button" to={`/titles/${unmatched}`}>
            {MATCH_BY_HAND_LABEL}
          </Link>
        )}
        {pickable && (
          <button type="button" onClick={() => setPicking(true)}>
            {RELEASE_CHOICE_LABEL.pick}…
          </button>
        )}
        {next && (
          <Link className="button" to={next.to}>
            {next.label}
          </Link>
        )}
        {newerFile && (
          <a className="button" href={NEWEST_RELEASE} target="_blank" rel="noreferrer">
            Upgrade
          </a>
        )}
      </div>
    ),
  };
}

/** `want` on a `file_incomplete`, beside its file on the Title page. */
export function WantFileAgain({ warning, about, off }: { warning: Warning; about?: string; /** Why it cannot be wanted. */ off?: Off }) {
  const action = useAction();
  const label = about && `${WARNING_ANSWER_LABEL.want} ${about}`;
  if (off) {
    return (
      <ButtonSecondary label={label} off={off}>
        {WARNING_ANSWER_LABEL.want}
      </ButtonSecondary>
    );
  }
  return (
    <>
      <button
        type="button"
        aria-label={label}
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
  if (loaded.status === "failed" && loaded.error.kind === "not_found") return <NotFound />;
  return (
    <section>
      <p className="form-page-back">
        <Link to={WARNINGS_PATH}>← Warnings</Link>
      </p>
      <PageHead
        title={loaded.status === "ready" ? (loaded.value.title ? titleWords(loaded.value) : <WarningSubject warning={loaded.value} />) : "Warning"}
      />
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
function aboutWords(warning: Warning, names: Names, clientName: string): string {
  if (warning.title) return [titleWords(warning), episodesLabel(partNumbers(warning.parts))].filter(Boolean).join(" ");
  if (warning.metadata_source) return METADATA_SOURCE_LABEL[warning.metadata_source];
  if (["client_unavailable", "hardlink_refused"].includes(warning.kind)) return clientName;
  if (warning.kind === "history_unreadable") return historySource(warning);
  if (isAutomations(warning.kind)) return failedAutomation(warning.message).name;
  if (warning.kind === "unknown_key" || warning.kind === "newer_file") return warning.reason ?? "";
  if (warning.item) return itemWords(warning.item);
  if (isCertificates(warning.kind)) return CUSTOM_CERTIFICATE;
  if (warning.kind === "setting_needed") return neededWords(warning);
  if (warning.kind === "no_media_path") return unplacedWords(warning);
  if (warning.kind === "metadata_expired") return EXPIRED_SUBJECT;
  if (warning.kind === "files_copied") return warning.paths.join(", ");
  if (warning.kind === "not_imported") return notImportedWords(warning);
  if (warning.kind === "password_sign_in") return PASSWORD_SIGN_IN;
  if (warning.kind === "provider_allows_no_one") return PROVIDER_SIGN_IN;
  if (warning.indexer_id) return names.tracker(warning.indexer_id);
  return warning.media_path_id ?? "";
}
