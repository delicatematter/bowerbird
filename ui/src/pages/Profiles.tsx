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
      <p className="muted">
        A Profile is a list of levels, best first. A release is taken only when it meets a level: its resolution, and
        a size in its range. Once something better than the file appears, Bowerbird collects releases for a while, then
        takes the highest level on offer, on target first, then the closest to the target. A file on target is never
        replaced within its level. Sizes are per hour of running time; the two-hour columns are what that comes to for
        a film.
      </p>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && loaded.value.profiles.map((profile) => <ProfileCard key={profile.id} profile={profile} />)}
    </section>
  );
}

function perHourRange(level: LevelSummary): string {
  return gbRange(level.min_gb_per_hour ?? null, level.max_gb_per_hour ?? null, " GB/h");
}

function ProfileCard({ profile }: { profile: ProfileSummary }) {
  return (
    <section className="panel profile">
      <div className="panel-head">
        <h2>{profile.id}</h2>
        <span className="muted">{profile.origin === "builtin" ? "Built in" : "Yours, in Config"}</span>
      </div>
      {profile.description && <p>{profile.description}</p>}
      <table className="list levels">
        <thead>
          <tr>
            <th>Level</th>
            <th>Resolution</th>
            <th>Size</th>
            <th>Target</th>
            <th>Two-hour film</th>
            <th>On target</th>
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
                  ? "the largest on offer"
                  : level.target_gb_per_hour == null
                    ? "none"
                    : `${level.target_gb_per_hour} GB/h`}
              </td>
              <td>
                {level.two_hours.largest
                  ? "the largest on offer"
                  : gbRange(level.two_hours.min_gb, level.two_hours.max_gb, " GB")}
                {level.two_hours.target_gb != null && `, target ${level.two_hours.target_gb} GB`}
              </td>
              <td>
                {level.two_hours.largest
                  ? "never: it takes the largest on offer, and nothing replaces a file within it"
                  : level.two_hours.on_target_min_gb == null
                    ? "never: nothing replaces a file within it"
                    : gbRange(level.two_hours.on_target_min_gb, level.two_hours.on_target_max_gb, " GB")}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="muted">
        {profile.choose_after_hours > 0
          ? `Chooses ${hoursWords(profile.choose_after_hours)} after the first better release is published`
          : "Chooses as soon as something better is found"}
        ; on target within {profile.tolerance_percent}% of the target.
      </p>
      {profile.except && (
        <details className="profile-details">
          <summary>Except</summary>
          <p className="muted">A release this matches is refused, whatever its level:</p>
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
          placeholder="Try a release name, e.g. Dune.2021.1080p.BluRay.x264-GROUP"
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
            Read as <b>{qualityLabel(result.quality)}</b>
            {result.per_hour && `, ${result.per_hour}`}:{" "}
            {result.level != null ? (
              <>
                taken, at level <b>{result.level}</b>
                {result.on_target && ", on target"}.
              </>
            ) : (
              `not taken: ${result.lacked ?? "it meets no level"}.`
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
