// The one Profile control.
import { TUNER_PATH } from "./tuner";
import type { ReactNode } from "react";
import { ErrorWords, Loading, useChoices } from "./common";
import { Link } from "./router";
import { levelBrief, ProfileLevels } from "./profile-levels";
import { DEFAULT_PROFILE_LABEL, dotJoined, NOT_SET } from "./words";

export function ProfileSelect(props: {
  value: string;
  onChange: (profileId: string) => void;
  disabled?: boolean;
  id?: string;
  label?: string;
  describedBy?: string;
  /** A word beside the box, such as how the Profile judges a held file. */
  beside?: ReactNode;
  /** A film's running time: its Levels read in GB. */
  minutes?: number | null;
  /** What it aims for in a few words, in place of its Levels and the Tuner link. */
  brief?: boolean;
  /** The box with the name alone, where its row has no more room. */
  alone?: boolean;
}) {
  const { value, onChange, disabled, id, label = "Profile", describedBy, beside, minutes, brief, alone } = props;
  const choices = useChoices();
  if (choices.status === "loading") return <Loading />;
  const profiles = choices.status === "ready" ? choices.value.profiles : [];
  const defaultId = choices.status === "ready" ? choices.value.new_want_profile_id : undefined;
  // The current one stays listed when Config no longer has it, or the list did not load.
  const ids = profiles.map((p) => p.id);
  if (value !== "" && !ids.includes(value)) ids.unshift(value);
  // The name alone in the box, so it shows whole; Default stands beside it, its Levels below.
  const chosen = profiles.find((p) => p.id === value);
  const failed = choices.status === "failed";
  return (
    <span className="profile-select">
      <span className="profile-pick-line">
        <select
          id={id}
          aria-label={label}
          aria-describedby={describedBy}
          aria-invalid={failed || undefined}
          value={value}
          disabled={disabled || failed}
          onChange={(e) => onChange(e.target.value)}
        >
          {value === "" && (
            <option value="" disabled>
              {NOT_SET}
            </option>
          )}
          {ids.map((profileId) => (
            <option key={profileId} value={profileId}>
              {profileId === defaultId && profileId !== value && !alone ? `${profileId} · ${DEFAULT_PROFILE_LABEL}` : profileId}
            </option>
          ))}
        </select>
        {failed ? (
          <span className="trouble">
            <ErrorWords error={choices.error} />
          </span>
        ) : (
          beside
        )}
        {alone ? null : brief ? chosen && <span className="type-small tone-info">{dotJoined([value === defaultId && DEFAULT_PROFILE_LABEL, levelBrief(chosen.levels[0])])}</span> : <Link to={TUNER_PATH}>Tuner</Link>}
        {/* Last, so a pick moves no link (rule 34). */}
        {value !== "" && value === defaultId && !alone && !brief && <span className="type-small tone-info">{DEFAULT_PROFILE_LABEL}</span>}
      </span>
      {chosen && !brief && !alone && <ProfileLevels levels={chosen.levels} minutes={minutes} />}
    </span>
  );
}
