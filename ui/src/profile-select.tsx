// The one Profile control.
import { type ReactNode, useEffect, useState } from "react";
import { ErrorBox, Loading, useAction, useChoices } from "./common";
import { Link } from "./router";
import { profileWords } from "./words";

/** Stands for "never upgrade" among the Profile ids, which are config ids and cannot hold a space. */
const NEVER = "never upgrade";

export function ProfileSelect(props: {
  value: string;
  onChange: (profileId: string) => void;
  /** Offers "never upgrade", for a Title. */
  never?: boolean;
  /** Offers no other Profile than `value`. */
  fixed?: boolean;
  disabled?: boolean;
  id?: string;
  label?: string;
  describedBy?: string;
  /** A word beside the box, such as how the Profile judges a held file. */
  beside?: ReactNode;
  /** A film's running time: its Levels read in GB. */
  minutes?: number | null;
}) {
  const { value, onChange, never, fixed, disabled, id, label = "Profile", describedBy, beside, minutes } = props;
  const choices = useChoices();
  if (choices.status === "loading") return <Loading />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  const { profiles } = choices.value;
  // The name alone in the box, so a phone shows it whole; its Levels go below.
  const chosen = profiles.find((p) => p.id === value);
  return (
    <span className="profile-select">
      <span className="profile-pick-line">
        <select id={id} aria-label={label} aria-describedby={describedBy} value={value} disabled={disabled} onChange={(e) => onChange(e.target.value)}>
          {value === "" && <option value="">No Profile</option>}
          {profiles.filter((p) => !fixed || p.id === value).map((p) => (
            <option key={p.id} value={p.id}>
              {p.id}
            </option>
          ))}
          {never && <option value={NEVER}>{NEVER}</option>}
        </select>
        {beside}
        <Link to="/settings/profiles">Profiles</Link>
      </span>
      {chosen && <span className="profile-levels muted">{profileWords(chosen, minutes)}</span>}
    </span>
  );
}

/** A Profile saved as soon as it is picked; `current` null is "never upgrade". Without
 * `onChoose`, only "never upgrade" can be picked. */
export function ProfileSetting(props: {
  current: string | null;
  onChoose?: (profileId: string) => Promise<unknown>;
  onNever?: () => Promise<unknown>;
  beside?: ReactNode;
  minutes?: number | null;
}) {
  const { onChoose, onNever, beside, minutes } = props;
  const current = props.current ?? (onNever ? NEVER : "");
  const action = useAction();
  const [picked, setPicked] = useState<string>();
  // The pick shows at once; the server's value replaces it once it answers or refuses.
  useEffect(() => setPicked(undefined), [current, action.error]);
  const choose = (id: string) => {
    setPicked(id);
    action.run(() => (id === NEVER && onNever ? onNever() : (onChoose?.(id) ?? Promise.resolve())));
  };
  return (
    <>
      <ProfileSelect value={picked ?? current} onChange={choose} never={!!onNever} fixed={!onChoose} disabled={action.pending} beside={beside} minutes={minutes} />
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}
