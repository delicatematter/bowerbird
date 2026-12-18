import { useEffect, useId, useRef, useState, type ChangeEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { PageHead } from "../page-head";
import { Confirm, useConfirm } from "../confirm";
import { ErrorBox, fieldOf, ItemTrouble, Loading, toOperationError, refusalWords, useAction, useChoices, useLoad } from "../common";
import { FieldError, namedChoice, type InputProps } from "../fields";
import { AddButton } from "../form";
import { LevelAxis, LevelLine, LevelsInput, marksOf, scaleOf, type Scale } from "../level-bar";
import type { LiveMessage } from "../live";
import { Link, navigate } from "../router";
import { TestButton } from "../test-button";
import type { ConfigListOutput, Item, NewWantProfileSetOutput, ProfileCheckOutput, ProfileSummary, Title, TitleListOutput } from "../types";
import { choiceWords, countOf, DEFAULT_PROFILE_LABEL, nameAndYear, qualityLabel, spanLabel, NO_SUCH_TITLE, NOT_TAKEN_LABEL, SIZE_IN_GB, TAKEN_LEVEL_LABEL, TEST_FAILED } from "../words";
import { ConfigItemForm, hasBuiltin, saveItems, type Seed } from "./SettingsBlocks";

const PROFILES = "/settings/profiles";
/** The add page's address; a Profile of that name would hide behind it, so the add form refuses it. */
const NEW = "new";

/** A Profile has sections, Levels and the Check: it opens on its own page. */
export const profilePage = (id?: string) => `${PROFILES}/${encodeURIComponent(id ?? NEW)}`;

/**
 * A built-in's description tells of its own Levels, so a save over it starts without one (rules.md).
 * Until then it reads as the default.
 */
const seed = ({ id, item: { description, ...item } }: ProfileSummary): Seed => ({ id, item, defaults: { description } });

const configApplied = (change: LiveMessage) => change.kind === "event" && change.event.name === "config_applied";

/**
 * Each Profile as a row: its Levels as bars on one scale, its Titles, and Default on the signed-in user's New Want
 * Profile. Built-in and Config Profiles look alike; only a Config one has a file to remove. Saving a built-in one
 * makes a Config Profile of its id, which Reset removes.
 */
export function Profiles() {
  const loaded = useChoices();
  const files = useLoad("config_list:profile", () => call<ConfigListOutput>("config_list", { kind: "profile" }), configApplied);
  const failed = loaded.status === "failed" ? loaded.error : files.status === "failed" ? files.error : undefined;
  const head = <PageHead title="Profiles" actions={<AddButton thing="Profile" onClick={() => navigate(profilePage())} />} />;
  if (failed) {
    return (
      <section>
        {head}
        <ErrorBox error={failed} />
      </section>
    );
  }
  if (loaded.status !== "ready" || files.status !== "ready") {
    return (
      <section>
        {head}
        <Loading />
      </section>
    );
  }
  const { profiles, titles, remove_refused, new_want_profile_id } = loaded.value;
  const onDisk = new Map((files.value.kinds[0]?.items ?? []).map((item) => [item.id, item]));
  const ids = [...new Set([...profiles.map((profile) => profile.id), ...onDisk.keys()])].sort();
  const scale = scaleOf(profiles.flatMap((profile) => profile.levels.flatMap((level) => Object.values(marksOf(level)))));
  return (
    <section>
      {head}
      <table className="list stack profile-rows">
        <thead>
          <tr>
            <th />
            <th className="level-bar-cell">
              <div className="level-line">
                {/* Holds the name column, so the axis lines up with the bars. */}
                <span />
                <LevelAxis scale={scale} />
              </div>
            </th>
            <th />
            <th />
          </tr>
        </thead>
        <tbody>
          {ids.map((id) => (
            <ProfileRow
              key={id}
              id={id}
              reset={hasBuiltin(profiles, id)}
              profile={profiles.find((profile) => profile.id === id)}
              file={onDisk.get(id)}
              titles={titles[id]}
              removeRefused={remove_refused[id]}
              isDefault={id === new_want_profile_id}
              scale={scale}
            />
          ))}
        </tbody>
      </table>
    </section>
  );
}

function ProfileRow(props: {
  id: string;
  profile?: ProfileSummary;
  reset: boolean;
  file?: Item;
  titles?: number;
  removeRefused?: string[];
  isDefault: boolean;
  scale: Scale;
}) {
  const { id, profile, file, reset } = props;
  const action = useAction();
  const confirm = useConfirm();
  const remove = useAction();
  const verb = reset ? "Reset" : "Remove";
  const used = props.titles ? countOf(props.titles, "Title") : undefined;
  const refused = props.removeRefused ?? [];
  return (
    <>
      <tr data-item={`profile/${id}`}>
        <td className="row-name">
          <span className="profile-name">
            {id}
            {props.isDefault && <span className="badge">{DEFAULT_PROFILE_LABEL}</span>}
          </span>
          {file && <ItemTrouble file={file} />}
        </td>
        <td className="level-bar-cell">
          {profile?.levels.map((level, index) => (
            <LevelLine key={index} level={level} scale={props.scale} />
          ))}
        </td>
        <td className="profile-titles">{used ?? null}</td>
        {/* The confirm opens in a row of its own: in this cell it squeezed the bars (#2219). */}
        <td className={confirm.asking ? "row-actions asking" : "row-actions"}>
          {/* The default row holds Make default's room unseen, so every row's buttons line up. */}
          {props.isDefault && (
            <button type="button" className="room" aria-hidden="true" tabIndex={-1} disabled>
              Make default
            </button>
          )}
          {!props.isDefault && profile && (
            <button
              type="button"
              aria-label={`Make ${id} default`}
              disabled={action.pending}
              onClick={() => action.run(() => call<NewWantProfileSetOutput>("new_want_profile_set", { profile_id: id }))}
            >
              Make default
            </button>
          )}
          <Link to={profilePage(id)} className="button">
            Edit
          </Link>
          {file && (
            <button ref={confirm.opener} type="button" aria-label={`${verb} ${id}`} onClick={() => confirm.ask(true)}>
              {verb}
            </button>
          )}
          {action.error && <ErrorBox error={action.error} />}
        </td>
      </tr>
      {file && confirm.asking && (
        <tr className="confirm-row">
          <td colSpan={4}>
            <Confirm
              as="span"
              action={refused.length > 0 ? undefined : verb}
              busy={remove.pending}
              onConfirm={() => remove.run(() => saveItems([{ kind: "profile", id, item: null }]), confirm.done)}
              onBack={confirm.back}
            >
              {refused.length > 0
                ? refusalWords(refused)
                : `${verb} ${id}${reset ? " to built-in" : ""}?${used ? ` Used by ${used}` : ""}`}
            </Confirm>
            {remove.error && <ErrorBox error={remove.error} />}
          </td>
        </tr>
      )}
    </>
  );
}

/** The Levels field as bars with handles; every other field as its shape draws it. */
const levelsInput = (props: InputProps) => (props.field.key === "levels" ? <LevelsInput {...props} /> : undefined);

/** One Profile's page, or the add page at `profilePage()`. */
export function ProfilePage({ id }: { id: string }) {
  const loaded = useChoices();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const adding = id === NEW;
  return (
    <ConfigItemForm
      key={id}
      kind="profile"
      id={adding ? undefined : id}
      seeds={loaded.value.profiles.filter((profile) => profile.origin === "builtin").map(seed)}
      reserved={[NEW]}
      input={levelsInput}
      back={{ to: PROFILES, label: "Profiles" }}
      onDone={() => navigate(PROFILES)}
      after={!adding && loaded.value.profiles.some((p) => p.id === id) && <Check profile={id} />}
    />
  );
}

/** The Check's answer as its result's first words read it. */
const checkWords = (result: ProfileCheckOutput) =>
  result.level != null && !result.rule_reason ? `${result.language_judged ? TAKEN_LEVEL_LABEL : "Level"} ${result.level}` : NOT_TAKEN_LABEL;

/** A Title as its field and suggestions read it. */
const titleWords = (title: Title) => nameAndYear(title.name, title.year);

/** The Titles whose name holds `typed`, as the Library lists them; the newest typing's answer wins. */
function useTitlesNamed(typed: string) {
  const [offered, setOffered] = useState<Title[]>([]);
  // A picked or pasted label's "(2017)" is in no Title's name.
  const name = typed.trim().replace(/\s*\(\d{4}\)$/, "");
  useEffect(() => {
    if (!name) return setOffered([]);
    let current = true;
    call<TitleListOutput>("title_list", { name, held: null, limit: 20 }).then(
      (page) => current && setOffered(page.items.map((item) => item.title)),
      () => current && setOffered([]),
    );
    return () => {
      current = false;
    };
  }, [name]);
  return offered;
}

const titleNamed = (typed: string, offered: Title[]) => namedChoice(typed, offered, (title) => [titleWords(title), title.name]);

function Check({ profile }: { profile: string }) {
  const [name, setName] = useState("");
  const [titleTyped, setTitleTyped] = useState("");
  const [titleRefused, setTitleRefused] = useState(false);
  const offered = useTitlesNamed(titleTyped);
  const titles = useId();
  const picked = titleNamed(titleTyped, offered);
  const [gb, setGb] = useState("");
  const [running, setRunning] = useState("");
  const [result, setResult] = useState<ProfileCheckOutput>();
  const [error, setError] = useState<OperationError>();
  const button = useRef<HTMLButtonElement>(null);
  const sizeRefused = Number(gb) < 0;
  const check = () => {
    setError(undefined);
    if (sizeRefused) {
      setResult(undefined);
      return Promise.resolve(undefined);
    }
    if (titleTyped.trim() && !picked) {
      setResult(undefined);
      setTitleRefused(true);
      return Promise.resolve(undefined);
    }
    const input: Record<string, unknown> = { profile_id: profile, release_name: name.trim() };
    if (picked) input.title_id = picked.id;
    if (Number(gb) > 0) input.bytes = Math.round(Number(gb) * 1e9);
    if (running.trim()) input.running = running.trim();
    return call<ProfileCheckOutput>("profile_check", input).then(
      (answer) => {
        setResult(answer);
        return checkWords(answer);
      },
      (e: unknown) => {
        const refused = toOperationError(e);
        setResult(undefined);
        setError(refused);
        // A refused running time shows at its field.
        return refused.kind === "invalid_input" && fieldOf(refused)?.[0] === "running" ? undefined : TEST_FAILED;
      },
    );
  };
  // Of the server's refusals only `running` (a Span) is at a field: the name is any text and the size is checked here.
  const at = error?.kind === "invalid_input" ? fieldOf(error) : undefined;
  const runningRefused = at?.[0] === "running" ? at[1] : undefined;
  const field = (id: string, label: string, input: ReactNode, refused?: string) => (
    <div className={`field${refused ? " invalid" : ""}`}>
      <label className="field-key" htmlFor={id}>
        {label}
      </label>
      <div className="field-value">
        {input}
        {refused && <FieldError>{refused}</FieldError>}
      </div>
    </div>
  );
  // A new value drops the refusal it answers.
  const edit = (set: (value: string) => void) => (event: ChangeEvent<HTMLInputElement>) => {
    set(event.target.value);
    if (runningRefused) setError(undefined);
  };
  return (
    <>
      <h2 className="section-title">Check</h2>
      {/* Inside the Profile's form: Enter here checks, it does not save. */}
      <div
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          button.current?.click();
        }}
      >
        {field("check-name", "Release name", <input id="check-name" type="text" placeholder="Film.2020.1080p.WEB-DL-GRP" value={name} onChange={edit(setName)} />)}
        {field(
          "check-size",
          "Size",
          <input id="check-size" type="number" min="0" step="any" placeholder="GB" value={gb} onChange={edit(setGb)} />,
          sizeRefused ? SIZE_IN_GB : undefined,
        )}
        {field(
          "check-running",
          "Running time",
          <input id="check-running" type="text" placeholder="2h10m" value={running} onChange={edit(setRunning)} />,
          runningRefused,
        )}
        {field(
          "check-title",
          "Title",
          <>
            <input
              id="check-title"
              type="text"
              placeholder="Film (2020)"
              list={titles}
              value={titleTyped}
              onChange={(event) => {
                setTitleTyped(event.target.value);
                setTitleRefused(false);
              }}
            />
            <datalist id={titles}>
              {offered.map((title) => (
                <option key={title.id} value={titleWords(title)} />
              ))}
            </datalist>
          </>,
          titleRefused ? NO_SUCH_TITLE : undefined,
        )}
        <div className="toolbar">
          <TestButton ref={button} verb="Check" name={name.trim()} disabled={!name.trim()} ask={check} />
        </div>
      </div>
      {error && !runningRefused && <ErrorBox error={error} />}
      {result && (
        <div className="check-result">
          <p>
            <b>{qualityLabel(result.quality)}</b> · {spanLabel(result.running.length)}
            {result.running.assumed && ", running time assumed"}
            {result.per_hour && ` · ${result.per_hour}`} ·{" "}
            {result.level != null && !result.rule_reason ? (
              <>
                {result.language_judged ? TAKEN_LEVEL_LABEL : "Level"} <b>{result.level}</b>
                {result.on_target && ", on target"}
                {!result.language_judged && ", language not checked"}
              </>
            ) : (
              <span className="trouble">
                {NOT_TAKEN_LABEL}: {result.rule_reason ?? result.lacked ?? "no Level"}
              </span>
            )}
          </p>
          <ul className="evaluated">
            {result.levels.map((level) => (
              <li key={level.level} className={level.met ? "on" : undefined}>
                {level.met ? "✓" : "✗"} Level {level.level}, {choiceWords(level.resolution)}
                <span className="muted"> · {level.why}</span>
              </li>
            ))}
          </ul>
          {result.warnings.map((warning) => (
            <p key={warning} className="muted">
              {warning}
            </p>
          ))}
        </div>
      )}
    </>
  );
}
