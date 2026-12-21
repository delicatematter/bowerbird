// Go Active (#3080): what switching to Active will download, then the switch. BEHAVIORS 5.13.
import { useState, type ReactNode } from "react";
import { ActionList, type ActionGroup } from "./action-list";
import { call } from "./api";
import { ErrorBox, toOperationError, useLoad } from "./common";
import { planGroups, storageChange } from "./compare";
import { Dialog } from "./form";
import { restarted } from "./live";
import type { Saved } from "./notice";
import { TrackerName } from "./tracker-names";
import type { OperationError, PlannedChoice, SettingsSaveOutput, ShadowPlanOutput } from "./types";
import { GO_ACTIVE_WORDS, countOf, dotJoined, nameAndYear, readSize } from "./words";

/** Go Active over the Compare page: the plan read once it opens. */
export function GoActive({ onClose }: { onClose: () => void }) {
  const plan = useLoad(
    "shadow_plan",
    () => call<ShadowPlanOutput>("shadow_plan", {}),
    (change) => change.kind === "event" && change.event.name === "release_shadowed",
  );
  const [refused, setRefused] = useState<OperationError>();
  const switchToActive = async (): Promise<Saved> => {
    setRefused(undefined);
    try {
      const saved = await call<SettingsSaveOutput>("settings_save", { values: { "serve.mode": "active" } });
      if (saved.errors.length > 0) {
        setRefused({ kind: "invalid_input", message: saved.errors.map((error) => error.message).join("; ") });
        return false;
      }
      if (saved.restarting) await restarted(saved.restart_in ?? 0);
      // The header reads the mode once, at load: Compare leaves it on the reload.
      location.assign("/");
      return {};
    } catch (error) {
      setRefused(toOperationError(error));
      return false;
    }
  };
  const failed = plan.status === "failed" ? plan.error : refused;
  return (
    <GoActiveDialog plan={plan.status === "ready" ? plan.value : undefined} onClose={onClose} onSwitch={switchToActive}>
      {failed && <ErrorBox error={failed} />}
    </GoActiveDialog>
  );
}

/** The dialog alone, drawn from `plan`; Loading until it is given. */
export function GoActiveDialog(props: { plan?: ShadowPlanOutput; onClose: () => void; onSwitch: () => Promise<Saved>; children?: ReactNode }) {
  const { plan } = props;
  return (
    <Dialog label={GO_ACTIVE_WORDS.title} className="go-active" submit="Switch to Active" loading={!plan} onClose={props.onClose} onSubmit={props.onSwitch} actions={props.children}>
      {plan && (
        <>
          <ActionList groups={groupsOf(plan)} />
          <h3 className="type-name tone-primary go-active-then">{GO_ACTIVE_WORDS.thenHead}</h3>
          <ul className="type-body tone-info go-active-then-lines">
            {GO_ACTIVE_WORDS.then.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </>
      )}
    </Dialog>
  );
}

function groupsOf(plan: ShadowPlanOutput): ActionGroup[] {
  const kinds: ActionGroup[] = planGroups(plan).map(({ kind, head, figures, choices }) => ({
    key: kind,
    head,
    figures,
    lines: choices.map(choiceLine),
  }));
  return [
    ...kinds,
    { key: "storage", head: GO_ACTIVE_WORDS.storage, figures: [signedReadSize(storageChange(plan))] },
    ...(plan.trackers.length > 0
      ? [
          {
            key: "trackers",
            head: GO_ACTIVE_WORDS.trackers,
            open: true,
            lines: plan.trackers.map((tracker) => ({
              key: tracker.indexer_id,
              name: <TrackerName id={tracker.indexer_id} />,
              detail: dotJoined([countOf(tracker.count, "download"), readSize(tracker.bytes)]),
            })),
          },
        ]
      : []),
  ];
}

const signedReadSize = (bytes: number) => `${bytes < 0 ? "−" : "+"}${readSize(Math.abs(bytes))}`;

function choiceLine(choice: PlannedChoice) {
  return {
    key: choice.job_id,
    name: dotJoined([nameAndYear(choice.name, choice.year), choice.parts]),
    detail: (
      <>
        <code>{choice.release}</code> · {choice.bytes == null ? GO_ACTIVE_WORDS.unknownSize : readSize(choice.bytes)} · <TrackerName id={choice.indexer_id} />
      </>
    ),
  };
}
