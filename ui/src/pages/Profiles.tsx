import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useLoad } from "../common";
import type { LevelSummary, ProfileCheckOutput, ProfileListOutput, ProfileSummary } from "../types";
import { gbRange, hoursWords, qualityLabel } from "../words";

/** Each Profile as it is written: its Levels best first, with a box to try a release name. */
export function Profiles() {
  const loaded = useLoad(
    "profile_list:full",
    () => call<ProfileListOutput>("profile_list"),
    (change) => change.kind === "event" && change.event.name === "config_applied",
  );
  return (
    <section>
      <div className="page-head">
        <h1>Profiles</h1>
      </div>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && loaded.value.profiles.map((profile) => <ProfileCard key={profile.id} profile={profile} />)}
    </section>
  );
}

function perHourRange(level: LevelSummary): string {
  return gbRange(level.min_gb_per_hour ?? null, level.max_gb_per_hour ?? null, " GB/h");
}

/** "2160p 16 GB/h · 1080p 5 GB/h": each Level's resolution and target, best first. */
function levelsLine(profile: ProfileSummary): string {
  return profile.levels
    .map((level) => {
      const size = level.two_hours.largest
        ? "largest"
        : level.target_gb_per_hour != null
          ? `${level.target_gb_per_hour} GB/h`
          : perHourRange(level);
      return `${level.resolution === "any" ? "any resolution" : level.resolution} ${size}`;
    })
    .join(" · ");
}

function ProfileCard({ profile }: { profile: ProfileSummary }) {
  return (
    <section className="panel profile">
      <div className="panel-head">
        <h2>{profile.id}</h2>
        <span className="muted">{profile.origin === "builtin" ? "Built in" : "Config"}</span>
      </div>
      <p>{levelsLine(profile)}</p>
      <dl className="fields">
        <dt>Chooses</dt>
        <dd>
          {profile.choose_after_hours > 0
            ? `${hoursWords(profile.choose_after_hours)} after the first better release`
            : "at once"}
        </dd>
        <dt>On target</dt>
        <dd>within {profile.tolerance_percent}% of the target</dd>
      </dl>
      <table className="list levels">
        <thead>
          <tr>
            <th>Level</th>
            <th>Resolution</th>
            <th>GB/h</th>
            <th>Target</th>
            <th>Two-hour film</th>
            <th>On target, two hours</th>
          </tr>
        </thead>
        <tbody>
          {profile.levels.map((level, index) => (
            <tr key={index}>
              <td className="muted">{index + 1}</td>
              <td className="level-name">{level.resolution}</td>
              <td>{perHourRange(level)}</td>
              <td>
                {level.two_hours.largest
                  ? "largest"
                  : level.target_gb_per_hour == null
                    ? "none"
                    : `${level.target_gb_per_hour} GB/h`}
              </td>
              <td>
                {level.two_hours.largest
                  ? "largest"
                  : gbRange(level.two_hours.min_gb, level.two_hours.max_gb, " GB")}
                {level.two_hours.target_gb != null && `, target ${level.two_hours.target_gb} GB`}
              </td>
              <td>
                {level.two_hours.largest || level.two_hours.on_target_min_gb == null
                  ? "any size"
                  : gbRange(level.two_hours.on_target_min_gb, level.two_hours.on_target_max_gb, " GB")}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {profile.except && (
        <details className="profile-details">
          <summary>Except</summary>
          <pre>
            <code>{profile.except}</code>
          </pre>
        </details>
      )}
      <Check profile={profile.id} />
    </section>
  );
}

function Check({ profile }: { profile: string }) {
  const [name, setName] = useState("");
  const [gb, setGb] = useState("");
  const [minutes, setMinutes] = useState("");
  const [result, setResult] = useState<ProfileCheckOutput>();
  const [error, setError] = useState<OperationError>();
  const check = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    setError(undefined);
    const input: Record<string, unknown> = { profile, name: name.trim() };
    if (Number(gb) > 0) input.bytes = Math.round(Number(gb) * 1e9);
    if (Number(minutes) > 0) input.running_minutes = Math.round(Number(minutes));
    call<ProfileCheckOutput>("profile_check", input)
      .then(setResult)
      .catch((e: unknown) => {
        setResult(undefined);
        setError(toOperationError(e));
      });
  };
  return (
    <>
      <form className="toolbar" onSubmit={check}>
        <input
          type="search"
          placeholder="Release name"
          aria-label="Release name to check"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <input
          type="number"
          min="0"
          step="any"
          placeholder="GB"
          aria-label="Size in GB"
          value={gb}
          onChange={(event) => setGb(event.target.value)}
        />
        <input
          type="number"
          min="1"
          placeholder="minutes"
          aria-label="Running time in minutes"
          value={minutes}
          onChange={(event) => setMinutes(event.target.value)}
        />
        <button type="submit" disabled={!name.trim()}>
          Check
        </button>
      </form>
      {error && <ErrorBox error={error} />}
      {result && (
        <div className="check-result">
          <p>
            <b>{qualityLabel(result.quality)}</b>
            {result.per_hour && ` · ${result.per_hour}`} ·{" "}
            {result.level != null ? (
              <>
                Taken, level <b>{result.level}</b>
                {result.on_target && ", on target"}
              </>
            ) : (
              <span className="trouble">Not taken: {result.lacked ?? "no level"}</span>
            )}
          </p>
          <ul className="evaluated">
            {result.levels.map((level) => (
              <li key={level.level} className={level.met ? "on" : undefined}>
                {level.met ? "✓" : "✗"} level {level.level}, {level.resolution}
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
