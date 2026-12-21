// The one Profile control.
import { TUNER_PATH } from "./tuner";
import { type ReactNode, useEffect, useState } from "react";
import { ErrorBox, ErrorWords, Loading, useAction, useChoices } from "./common";
import { Link } from "./router";
import { ProfileLevels } from "./profile-levels";
import { type Changed, type Titled, sayChanged } from "./notice";
import { DEFAULT_PROFILE_LABEL } from "./words";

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
  /** None stays a choice beside a chosen Profile. */
  none?: boolean;
  /** The empty choice's word. */
  empty?: string;
}) {
  const { value, onChange, disabled, id, label = "Profile", describedBy, beside, minutes, none, empty = "None" } = props;
  const choices = useChoices();
  if (choices.status === "loading") return <Loading />;
  const profiles = choices.status === "ready" ? choices.value.profiles : [];
  const defaultId = choices.status === "ready" ? choices.value.new_want_profile_id : undefined;
  // The current one stays listed when Config no longer has it, or the list did not load.
  const ids = profiles.map((p) => p.id);
  if (value !== "" && !ids.includes(value)) ids.unshift(value);
  // The name alone in the box, so a phone shows it whole; its Levels go below.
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
          {(value === "" || none) && <option value="">{empty}</option>}
          {ids.map((profileId) => (
            <option key={profileId} value={profileId}>
              {profileId === defaultId ? `${profileId} · ${DEFAULT_PROFILE_LABEL}` : profileId}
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
        <Link to={TUNER_PATH}>Tuner</Link>
      </span>
      {chosen && <ProfileLevels levels={chosen.levels} minutes={minutes} />}
    </span>
  );
}

/** A Profile saved as soon as it is picked, saying what it did; `current` null is none yet, and "" is None picked. */
export function ProfileSetting(props: {
  title: Titled;
  current: string | null;
  onChoose: (profileId: string) => Promise<Changed>;
  beside?: ReactNode;
  minutes?: number | null;
  none?: boolean;
}) {
  const { title, onChoose, beside, minutes, none } = props;
  const current = props.current ?? "";
  const action = useAction();
  const [picked, setPicked] = useState<string>();
  // The pick shows at once; the server's value replaces it once it answers or refuses.
  useEffect(() => setPicked(undefined), [current, action.error]);
  const choose = (id: string) => {
    setPicked(id);
    action.run(() => onChoose(id), (changed) => sayChanged(title, changed));
  };
  return (
    <>
      <ProfileSelect value={picked ?? current} onChange={choose} disabled={action.pending} beside={beside} minutes={minutes} none={none} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
