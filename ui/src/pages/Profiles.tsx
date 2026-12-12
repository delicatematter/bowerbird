import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useLoad } from "../common";
import type { LevelSummary, ProfileCheckOutput, ProfileListOutput, ProfileSummary } from "../types";
import { gbRange, qualityLabel } from "../words";
import { ConfigKind, type Seed } from "./SettingsBlocks";

/** Each Profile as fields, its Levels as rows. Saving a built-in one makes a Config Profile of its id. */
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
      {loaded.status === "ready" && (
        <ConfigKind
          kind="profile"
          seeds={loaded.value.profiles.filter((profile) => profile.origin === "builtin").map(seed)}
          extra={(id) => {
            const profile = loaded.value.profiles.find((p) => p.id === id);
            return (
              profile && (
                <>
                  <p className="muted">{levelsLine(profile)}</p>
                  <Check profile={profile.id} />
                </>
              )
            );
          }}
        />
      )}
    </section>
  );
}

/** A built-in Profile as a Config item would hold it. */
function seed(profile: ProfileSummary): Seed {
  return {
    id: profile.id,
    label: "Built in",
    item: {
      description: profile.description,
      except: profile.except,
      choose_after_hours: profile.choose_after_hours,
      tolerance_percent: profile.tolerance_percent,
      levels: profile.levels.map((level) => ({
        resolution: level.resolution,
        min_gb_per_hour: level.min_gb_per_hour ?? null,
        target_gb_per_hour: level.target_gb_per_hour ?? null,
        max_gb_per_hour: level.max_gb_per_hour ?? null,
      })),
    },
  };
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
