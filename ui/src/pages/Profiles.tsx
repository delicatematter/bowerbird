import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { ErrorBox, Loading, toOperationError, useLoad } from "../common";
import type { ProfileCheckOutput, ProfileListOutput, ProfileSummary } from "../types";
import { qualityLabel } from "../words";

/** Each Profile as it is written: its Tiers best first and its Cutoff, with a box to try a release name. */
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
        A Profile is what Bowerbird looks for. A release is taken when it matches a Tier; a file is replaced only by a
        release in a better Tier, and upgrading stops once the file on disk meets the Cutoff.
      </p>
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" && loaded.value.profiles.map((profile) => <ProfileCard key={profile.id} profile={profile} />)}
    </section>
  );
}

function ProfileCard({ profile }: { profile: ProfileSummary }) {
  return (
    <section className="panel profile">
      <div className="panel-head">
        <h2>{profile.id}</h2>
        <span className="muted">{profile.origin === "builtin" ? "Built in" : "Yours, in Config"}</span>
      </div>
      {profile.description ? (
        <p>{profile.description}</p>
      ) : (
        <p>
          {profile.cutoff
            ? "Stops upgrading once the file on disk meets its Cutoff."
            : "Upgrades until the file is in the first Tier."}
        </p>
      )}
      <table className="list tiers">
        <tbody>
          {profile.tiers.map((tier, index) => (
            <tr key={tier.name}>
              <td className="muted">{index + 1}</td>
              <td className="tier-name">{tier.name}</td>
              <td>
                <code>{tier.matches}</code>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {profile.cutoff && (
        <details className="profile-details">
          <summary>Details</summary>
          <p className="muted">Upgrading stops once the file on disk matches its Cutoff:</p>
          <pre>
            <code>{profile.cutoff}</code>
          </pre>
        </details>
      )}
      <Check profile={profile.id} />
    </section>
  );
}

function Check({ profile }: { profile: string }) {
  const [name, setName] = useState("");
  const [result, setResult] = useState<ProfileCheckOutput>();
  const [error, setError] = useState<OperationError>();
  const check = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    setError(undefined);
    call<ProfileCheckOutput>("profile_check", { profile, name: name.trim() })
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
        <button type="submit" disabled={!name.trim()}>
          Check
        </button>
      </form>
      {error && <ErrorBox error={error} />}
      {result && (
        <div className="check-result">
          <p>
            Read as <b>{qualityLabel(result.quality)}</b>:{" "}
            {result.tier ? (
              <>
                taken, in Tier <b>{result.tier}</b>
                {result.cutoff?.matched && "; good enough to stop upgrading"}.
              </>
            ) : (
              "not taken: it matches no Tier."
            )}
          </p>
          <ul className="evaluated">
            {result.tiers.map((tier) => (
              <li key={tier.name} className={tier.matched ? "on" : undefined}>
                {tier.matched ? "✓" : "✗"} {tier.name}
                {!tier.matched && <span className="muted"> · {tier.why}</span>}
                {tier.false_part && (
                  <>
                    {" "}
                    <code className="muted">{tier.false_part}</code>
                  </>
                )}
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
