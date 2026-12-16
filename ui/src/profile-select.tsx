// The one Profile control.
import { type ReactNode, useEffect, useState } from "react";
import { ErrorBox, ErrorWords, Loading, useAction, useChoices } from "./common";
import { Link } from "./router";
import { Switch } from "./switch";
import { ProfileLevels } from "./level-bar";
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
}) {
  const { value, onChange, disabled, id, label = "Profile", describedBy, beside, minutes } = props;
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
          {value === "" && <option value="">None</option>}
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
        <Link to="/settings/profiles">Profiles</Link>
      </span>
      {chosen && <ProfileLevels levels={chosen.levels} minutes={minutes} />}
    </span>
  );
}

/** A Profile saved as soon as it is picked; `current` null is none yet. */
export function ProfileSetting(props: {
  current: string | null;
  onChoose: (profileId: string) => Promise<unknown>;
  beside?: ReactNode;
  minutes?: number | null;
}) {
  const { onChoose, beside, minutes } = props;
  const current = props.current ?? "";
  const action = useAction();
  const [picked, setPicked] = useState<string>();
  // The pick shows at once; the server's value replaces it once it answers or refuses.
  useEffect(() => setPicked(undefined), [current, action.error]);
  const choose = (id: string) => {
    setPicked(id);
    action.run(() => onChoose(id));
  };
  return (
    <>
      <ProfileSelect value={picked ?? current} onChange={choose} disabled={action.pending} beside={beside} minutes={minutes} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

/** A Title's never upgrade, saved as soon as it is flipped. */
export function NeverUpgrade(props: { on: boolean; onSet: (on: boolean) => Promise<unknown> }) {
  const action = useAction();
  const [flipped, setFlipped] = useState<boolean>();
  useEffect(() => setFlipped(undefined), [props.on, action.error]);
  const set = (on: boolean) => {
    setFlipped(on);
    action.run(() => props.onSet(on));
  };
  return (
    <>
      <Switch on={flipped ?? props.on} label="Never upgrade" disabled={action.pending} onChange={set} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
