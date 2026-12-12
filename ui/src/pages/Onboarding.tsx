import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useAction, useLoad } from "../common";
import type { LiveMessage } from "../live";
import { navigate } from "../router";
import type { FilesystemPreset, RootListOutput, ScheduleListOutput, OnboardingGetOutput, When } from "../types";
import { loadSchedules } from "./Schedules";

/** Media paths, then the first import; `onboarding_get` sends a person here until a Root exists or they skip. */
export const ONBOARDING_PATH = "/start";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

export function Onboarding() {
  const [step, setStep] = useState<"paths" | "import">("paths");
  const skip = useAction();
  return (
    <section className="onboarding">
      <div className="page-head">
        <h1>{step === "paths" ? "Media paths" : "Import"}</h1>
        <span className="count">{step === "paths" ? "1 of 2" : "2 of 2"}</span>
      </div>
      {step === "paths" ? <Paths onNext={() => setStep("import")} /> : <Import />}
      <p>
        <button type="button" className="link" disabled={skip.pending} onClick={() => skip.run(() => call("onboarding_skip"), () => navigate("/"))}>
          Skip
        </button>
      </p>
      {skip.error && <ErrorBox error={skip.error} />}
    </section>
  );
}

const FILESYSTEMS: FilesystemPreset[] = ["zfs", "btrfs", "xfs", "plain"];

/** `root_add` errors lead with their field: `path: no folder at …`. */
function fieldOf(error: OperationError | undefined): [string, string] | undefined {
  const match = error && /^([a-z_.]+): (.*)$/s.exec(error.message);
  return match?.[1] && match[2] ? [match[1], match[2]] : undefined;
}

const nameOf = (path: string) =>
  (path.split("/").filter(Boolean).pop() ?? "")
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, "-")
    .replace(/^-+|-+$/g, "");

function Paths({ onNext }: { onNext: () => void }) {
  // No Library yet answers not_found: no Root either.
  const roots = useLoad(
    "root_list",
    () =>
      call<RootListOutput>("root_list").catch((e: unknown) => {
        if (toOperationError(e).kind === "not_found") return { roots: {} };
        throw e;
      }),
    onboardingChanged,
  );
  const [path, setPath] = useState("");
  const [name, setName] = useState<string>();
  const [filesystem, setFilesystem] = useState("");
  const [isDefault, setDefault] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  if (roots.status === "loading") return <Loading />;
  if (roots.status === "failed") return <ErrorBox error={roots.error} />;
  const added = Object.entries(roots.value.roots);
  const rootId = name ?? nameOf(path);
  const field = fieldOf(error);
  const under = (key: string) => field !== undefined && (field[0] === key || field[0].startsWith(`${key}.`));
  const beside = (key: string) => (under(key) ? <span className="field-error">{field?.[1]}</span> : null);
  const besideAny = ["path", "root_id", "storage"].some(under);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const storage = filesystem ? { filesystem } : undefined;
    call("root_add", { root_id: rootId, path, storage, default: isDefault })
      .then(() => {
        setPath("");
        setName(undefined);
        setDefault(false);
      })
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <>
      {added.length > 0 && (
        <table className="list">
          <tbody>
            {added.map(([id, root]) => (
              <tr key={id}>
                <td>
                  <code>{id}</code>
                </td>
                <td>
                  <code>{root.path}</code>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <form className="sign-in-form" onSubmit={submit}>
        <label>
          Path
          <input required autoFocus placeholder="/srv/media" value={path} onChange={(e) => setPath(e.target.value)} />
          {beside("path")}
        </label>
        <label>
          Name
          <input required value={rootId} onChange={(e) => setName(e.target.value)} />
          {beside("root_id")}
        </label>
        <label>
          Storage
          <select value={filesystem} onChange={(e) => setFilesystem(e.target.value)}>
            <option value="">Probe</option>
            {FILESYSTEMS.map((fs) => (
              <option key={fs} value={fs}>
                {fs}
              </option>
            ))}
          </select>
          {beside("storage")}
        </label>
        {added.length > 0 && (
          <label className="check">
            <input type="checkbox" checked={isDefault} onChange={(e) => setDefault(e.target.checked)} /> Default
          </label>
        )}
        {error && !besideAny && <ErrorBox error={error} />}
        <button type="submit" disabled={busy}>
          Add
        </button>
      </form>
      <p>
        <button type="button" className="primary" disabled={added.length === 0} onClick={onNext}>
          Next
        </button>
      </p>
    </>
  );
}

type First = "now" | "at" | "later";
type Then = "6h" | "daily" | "weekly" | "never";

/** `at` on `day` (0 today, 1 tomorrow) by the server's clock and offset; whole seconds, as the server takes them. */
function instantOf(serverNow: string, offset: string, at: string, day: number): string {
  const sign = offset.startsWith("-") ? -1 : 1;
  const [oh, om] = offset.slice(1).split(":").map(Number);
  const shift = sign * ((oh ?? 0) * 60 + (om ?? 0)) * 60_000;
  const [h, m] = at.split(":").map(Number);
  const local = Date.parse(serverNow) + shift;
  const midnight = Math.floor(local / 86_400_000) * 86_400_000;
  return new Date(midnight + day * 86_400_000 + ((h ?? 0) * 60 + (m ?? 0)) * 60_000 - shift)
    .toISOString()
    .replace(/\.\d{3}Z$/, "Z");
}

function Import() {
  const loaded = useLoad("schedule_list", loadSchedules, false);
  const [first, setFirst] = useState<First>("now");
  const [at, setAt] = useState("03:00");
  const [day, setDay] = useState(1);
  const [then, setThen] = useState<Then>("6h");
  const save = useAction();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const scan = loaded.value.schedules.find((s) => s.name === "library_scan");
  if (!scan) return null;
  const when: When =
    then === "daily" ? { daily: { at } } : then === "weekly" ? { weekly: { day: "sunday", at } } : { every: { minutes: 360 } };
  // "today" at a time already past means the same time tomorrow, not a scan at once.
  const upcoming = (now: string, offset: string) => {
    const chosen = instantOf(now, offset, at, day);
    return Date.parse(chosen) > Date.parse(now) ? chosen : instantOf(now, offset, at, day + 1);
  };
  const done = async (list: ScheduleListOutput) => {
    const id = scan.id;
    if (then === "never") {
      await call("schedule_set", { schedule_id: id, on: false });
      // Not awaited: the scan can outlast the page, and the Library fills as it goes.
      if (first === "now") void call("schedule_run", { schedule_id: id });
      return;
    }
    const next_run_at = first === "now" ? list.now : first === "at" ? upcoming(list.now, scan.utc_offset) : undefined;
    await call("schedule_set", { schedule_id: id, on: true, when, next_run_at });
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.run(
      () => loadSchedules().then(done),
      () => navigate("/"),
    );
  };
  return (
    <form className="sign-in-form" onSubmit={submit}>
      <fieldset>
        <legend>First scan</legend>
        {(["now", "at", "later"] as First[]).map((value) => (
          <label key={value} className="check">
            <input type="radio" name="first" checked={first === value} onChange={() => setFirst(value)} />{" "}
            {value === "now" ? "Now" : value === "at" ? "At" : "Not yet"}
          </label>
        ))}
        {first === "at" && (
          <span>
            <input type="time" aria-label="At" required value={at} onChange={(e) => setAt(e.target.value)} />{" "}
            <select aria-label="Day" value={day} onChange={(e) => setDay(Number(e.target.value))}>
              <option value={0}>today</option>
              <option value={1}>tomorrow</option>
            </select>
          </span>
        )}
      </fieldset>
      <label>
        Then
        <select value={then} onChange={(e) => setThen(e.target.value as Then)}>
          <option value="6h">Every 6 h</option>
          <option value="daily">Daily</option>
          <option value="weekly">Weekly</option>
          <option value="never" disabled={first === "at"}>
            Never
          </option>
        </select>
      </label>
      {save.error && <ErrorBox error={save.error} />}
      <button type="submit" className="primary" disabled={save.pending}>
        Done
      </button>
    </form>
  );
}
