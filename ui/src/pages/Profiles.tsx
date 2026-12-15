import { useState } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useChoices } from "../common";
import { navigate } from "../router";
import type { ProfileCheckOutput, ProfileSummary } from "../types";
import { countOf, profileWords, qualityLabel } from "../words";
import { ConfigItemForm, ConfigList, type Seed } from "./SettingsBlocks";

const PROFILES = "/settings/profiles";
/** The add page's address; a Profile of that name would hide behind it, so the add form refuses it. */
const NEW = "new";

/** A Profile has sections, Levels and the Check: it opens on its own page. */
export const profilePage = (id?: string) => `${PROFILES}/${encodeURIComponent(id ?? NEW)}`;

const seed = (profile: ProfileSummary): Seed => ({ id: profile.id, label: "Built in", item: profile.item });

/** Each Profile as a row. Saving a built-in one makes a Config Profile of its id. */
export function Profiles() {
  const loaded = useChoices();
  return (
    <section>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && (
        <ConfigList
          kind="profile"
          page
          pageOf={profilePage}
          seeds={loaded.value.profiles.filter((profile) => profile.origin === "builtin").map(seed)}
          summary={(id) => {
            const profile = loaded.value.profiles.find((p) => p.id === id);
            const users = loaded.value.new_want_users[id];
            const titles = loaded.value.titles[id];
            return (
              profile && (
                <>
                  {profileWords(profile)}
                  {titles && ` · ${countOf(titles, "Title")}`}
                  {users && ` · new Wants for ${users.join(", ")}`}
                </>
              )
            );
          }}
        />
      )}
    </section>
  );
}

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
      back={{ to: PROFILES, label: "Profiles" }}
      onDone={() => navigate(PROFILES)}
    >
      {!adding && loaded.value.profiles.some((p) => p.id === id) && <Check profile={id} />}
    </ConfigItemForm>
  );
}

function Check({ profile }: { profile: string }) {
  const [name, setName] = useState("");
  const [gb, setGb] = useState("");
  const [running, setRunning] = useState("");
  const [result, setResult] = useState<ProfileCheckOutput>();
  const [error, setError] = useState<OperationError>();
  const check = () => {
    if (!name.trim()) return;
    setError(undefined);
    const input: Record<string, unknown> = { profile_id: profile, release_name: name.trim() };
    if (Number(gb) > 0) input.bytes = Math.round(Number(gb) * 1e9);
    if (running.trim()) input.running = running.trim();
    call<ProfileCheckOutput>("profile_check", input)
      .then(setResult)
      .catch((e: unknown) => {
        setResult(undefined);
        setError(toOperationError(e));
      });
  };
  return (
    <>
      <h2 className="section-title">Check</h2>
      {/* Inside the Profile's form: Enter here checks, it does not save. */}
      <div
        className="toolbar"
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          check();
        }}
      >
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
          placeholder="2h10m"
          aria-label="Running time"
          value={running}
          onChange={(event) => setRunning(event.target.value)}
        />
        <button type="button" disabled={!name.trim()} onClick={check}>
          Check
        </button>
      </div>
      {error && <ErrorBox error={error} />}
      {result && (
        <div className="check-result">
          <p>
            <b>{qualityLabel(result.quality)}</b> · {result.running.length}
            {result.running.assumed && ", running time assumed"}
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
