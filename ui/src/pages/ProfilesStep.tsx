import { useState, type CSSProperties } from "react";
import { call } from "../api";
import { ButtonPrimary } from "../button";
import { Checkbox } from "../checkbox";
import { Empty, ErrorBox, Loading, useAction, useLoad } from "../common";
import { FormHold, SubmitButton } from "../form-hold";
import { ProfileLevels } from "../profile-levels";
import type { OnboardingGetOutput, OnboardingProfilesOutput, SetupProfile } from "../types";
import { Link } from "../router";
import { TUNER_PATH } from "../tuner";
import { choiceWords } from "../words";

/** Onboarding's Profiles step: whether each shipped Profile also takes the resolution below, until its own is out. */
export function ProfilesStep({ onNext }: { onNext: () => void }) {
  const state = useLoad("onboarding_get", () => call<OnboardingGetOutput>("onboarding_get"));
  if (state.status === "failed") return <ErrorBox error={state.error} />;
  if (state.status !== "ready") return <Loading />;
  if (state.value.profiles.length === 0)
    return (
      <>
        <Empty title="Nothing to choose">
          <Link to={TUNER_PATH}>Tuner</Link>
        </Empty>
        <p className="actions">
          <ButtonPrimary onClick={onNext}>Next</ButtonPrimary>
        </p>
      </>
    );
  return <Questions asked={state.value.profiles} onNext={onNext} />;
}

const KIND = { lossless: "Remuxes and full discs", compressed: "Web Releases and encodes" } as const;

function Questions({ asked, onNext }: { asked: SetupProfile[]; onNext: () => void }) {
  const [lower, setLower] = useState(() => asked.filter((one) => one.allow_lower).map((one) => one.id));
  const save = useAction();
  const next = () => void save.run(() => call<OnboardingProfilesOutput>("onboarding_profiles", { allow_lower: lower }), onNext);
  return (
    <FormHold>
      <div className="paths-step">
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
                  <Checkbox type="switch" on={on} label={`${one.id}: ${label}`} onChange={(to) => setLower(to ? [...lower, one.id] : lower.filter((id) => id !== one.id))} /> {label}
                </label>
                <ProfileLevels levels={on ? [...one.levels, ...one.lower] : one.levels} />
              </section>
            );
          })}
        </div>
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
