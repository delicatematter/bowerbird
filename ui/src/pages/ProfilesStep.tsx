import { useState, type CSSProperties } from "react";
import { call } from "../api";
import { Checkbox } from "../checkbox";
import { ErrorBox, Loading, useAction, useChoices, useLoad } from "../common";
import { FormHold, SubmitButton } from "../form-hold";
import { ProfileLevels } from "../profile-levels";
import { ProfileSelect } from "../profile-select";
import type { NewWantProfileSetOutput, OnboardingGetOutput, OnboardingProfilesOutput, SetupProfile } from "../types";
import { choiceWords } from "../words";

/** Onboarding's Profiles step: the Profile a new film or show gets, and whether each shipped Profile also takes the resolution below, until its own is out. */
export function ProfilesStep({ onNext }: { onNext: () => void }) {
  const state = useLoad("onboarding_get", () => call<OnboardingGetOutput>("onboarding_get"));
  const choices = useChoices();
  if (state.status === "failed") return <ErrorBox error={state.error} />;
  if (choices.status === "failed") return <ErrorBox error={choices.error} />;
  if (state.status !== "ready" || choices.status !== "ready") return <Loading />;
  return <Questions asked={state.value.profiles} current={choices.value.new_want_profile_id} onNext={onNext} />;
}

const KIND = { lossless: "Remuxes and full discs", compressed: "Web Releases and encodes" } as const;

function Questions({ asked, current, onNext }: { asked: SetupProfile[]; current: string; onNext: () => void }) {
  const [picked, setPicked] = useState<string>();
  const [lower, setLower] = useState(() => asked.filter((one) => one.allow_lower).map((one) => one.id));
  const save = useAction();
  const next = () =>
    void save.run(async () => {
      if (picked !== undefined && picked !== current) await call<NewWantProfileSetOutput>("new_want_profile_set", { profile_id: picked });
      if (asked.length > 0) await call<OnboardingProfilesOutput>("onboarding_profiles", { allow_lower: lower });
    }, onNext);
  return (
    <FormHold>
      <div className="paths-step">
        <div className="sign-in-form">
          <label>
            Profile for new films and shows
            {/* The cards show each one's Levels; with none left to ask about, this does. */}
            <ProfileSelect label="Profile for new films and shows" value={picked ?? current} onChange={setPicked} brief={asked.length > 0} />
          </label>
        </div>
        {asked.length > 0 && <Lower asked={asked} lower={lower} onLower={setLower} />}
        {save.error && <ErrorBox error={save.error} />}
        <p className="actions">
          <SubmitButton disabled={save.pending} onClick={next}>
            Next
          </SubmitButton>
        </p>
      </div>
    </FormHold>
  );
}

/** Whether each Profile also takes the Levels below its own. */
function Lower({ asked, lower, onLower }: { asked: SetupProfile[]; lower: string[]; onLower: (ids: string[]) => void }) {
  return (
    <>
      <h2>What you accept</h2>
      <p>
        Every film and show has a Profile, which says what to download for it. Each of these takes one resolution. Allow the one below it to have something to
        watch sooner: Bowerbird replaces it once the better one is out.
      </p>
      <div className="kind-slots" style={{ "--kinds": 2 } as CSSProperties}>
        {asked.map((one) => {
          const on = lower.includes(one.id);
          const own = one.levels[0];
          const label = `Allow ${choiceWords(one.lower.at(-1)?.resolution ?? "")} until ${choiceWords(own?.resolution ?? "")} is out`;
          return (
            <section key={one.id} className="kind-slot" aria-label={one.id}>
              <h3>{one.id}</h3>
              <p>{own?.compression && KIND[own.compression]}</p>
              <label className="check">
                <Checkbox type="switch" on={on} label={`${one.id}: ${label}`} onChange={(to) => onLower(to ? [...lower, one.id] : lower.filter((id) => id !== one.id))} /> {label}
              </label>
              <ProfileLevels levels={on ? [...one.levels, ...one.lower] : one.levels} />
            </section>
          );
        })}
      </div>
    </>
  );
}
