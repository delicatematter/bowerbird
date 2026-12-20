// A Release name judged against one Profile, saved or tried (#2658): what the Tuner's Profile dialog checks.
import { useEffect, useId, useRef, useState, type ChangeEvent, type ReactNode } from "react";
import { call, type OperationError } from "./api";
import { ErrorBox, fieldOf, toOperationError } from "./common";
import { FieldError, namedChoice, UnitInput } from "./fields";
import { GB, MINUTES } from "./units";
import { TestButton } from "./test-button";
import type { Profile, ProfileCheckOutput, Title, TitleListOutput } from "./types";
import { A_NUMBER, choiceWords, nameAndYear, qualityLabel, sizeBytes, spanLabel, spanSeconds, NO_SUCH_TITLE, NOT_TAKEN_LABEL, SIZE_IN_GB, TAKEN_LEVEL_LABEL, TEST_FAILED } from "./words";

/** The Check's answer as its result's first words read it. */
const checkWords = (result: ProfileCheckOutput) =>
  result.level != null && !result.rule_reason ? `${result.language_judged ? TAKEN_LEVEL_LABEL : "Level"} ${result.level}` : NOT_TAKEN_LABEL;

/** A Title as its field and suggestions read it. */
export const titleWords = (title: Title) => nameAndYear(title.name, title.year);

/** The Titles whose name holds `typed`, as the Library lists them; the newest typing's answer wins. */
export const useTitlesNamed = (typed: string, held: boolean | null = null) => useTitlesLookup(typed, held).offered;

/** `waiting`: the lookup for `typed` has not answered, so `offered` is the one for an earlier typing. */
export function useTitlesLookup(typed: string, held: boolean | null = null) {
  const [offered, setOffered] = useState<Title[]>([]);
  const [answered, setAnswered] = useState("");
  // A picked or pasted label's "(2017)" is in no Title's name.
  const name = typed.trim().replace(/\s*\(\d{4}\)$/, "");
  useEffect(() => {
    if (!name) return setOffered([]);
    let current = true;
    const answer = (titles: Title[]) => {
      if (!current) return;
      setOffered(titles);
      setAnswered(name);
    };
    call<TitleListOutput>("title_list", { name, held, limit: 20 }).then(
      (page) => answer(page.items.map((item) => item.title)),
      () => answer([]),
    );
    return () => {
      current = false;
    };
  }, [name, held]);
  return { offered, waiting: name !== "" && answered !== name };
}

export const titleNamed = (typed: string, offered: Title[]) => namedChoice(typed, offered, (title) => [titleWords(title), title.name]);

/** `draft`, when given, is judged in place of the saved `profile`. */
export function Check({ profile, draft }: { profile: string; draft?: Profile }) {
  const [name, setName] = useState("");
  const [titleTyped, setTitleTyped] = useState("");
  const [titleRefused, setTitleRefused] = useState(false);
  const offered = useTitlesNamed(titleTyped);
  const titles = useId();
  const picked = titleNamed(titleTyped, offered);
  const [size, setSize] = useState<string>();
  const [running, setRunning] = useState<string>();
  const [result, setResult] = useState<ProfileCheckOutput>();
  const [error, setError] = useState<OperationError>();
  const button = useRef<HTMLButtonElement>(null);
  const bytes = size === undefined ? 0 : sizeBytes(size);
  const sizeRefused = bytes === null;
  const runningWrong = running !== undefined && spanSeconds(running) === null;
  const check = () => {
    setError(undefined);
    if (sizeRefused || runningWrong) {
      setResult(undefined);
      return Promise.resolve(undefined);
    }
    if (titleTyped.trim() && !picked) {
      setResult(undefined);
      setTitleRefused(true);
      return Promise.resolve(undefined);
    }
    const input: Record<string, unknown> = draft ? { draft, release_name: name.trim() } : { profile_id: profile, release_name: name.trim() };
    if (picked) input.title_id = picked.id;
    if (bytes) input.bytes = bytes;
    if (running) input.running = running;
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
  const retyped = (set: (stored: string | undefined) => void) => (stored: string | undefined) => {
    set(stored);
    if (runningRefused) setError(undefined);
  };
  return (
    <>
      <h3>Check</h3>
      {/* Inside the dialog's form: Enter here checks. */}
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
          <UnitInput id="check-size" label="Size" unit={GB} digits={6} stored={size} onChange={retyped(setSize)} />,
          sizeRefused ? SIZE_IN_GB : undefined,
        )}
        {field(
          "check-running",
          "Running time",
          <UnitInput id="check-running" label="Running time" unit={MINUTES} digits={4} stored={running} onChange={retyped(setRunning)} />,
          runningWrong ? A_NUMBER : runningRefused,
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
