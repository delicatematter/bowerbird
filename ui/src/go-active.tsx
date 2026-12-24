// Go Active: what switching to Active will download, then the switch. BEHAVIORS 5.13.
import { useState, type ReactNode } from "react";
import { ActionList, type ActionGroup } from "./action-list";
import { call } from "./api";
import { ErrorBox, toOperationError, useLoad } from "./common";
import { planGroups, storageChange } from "./compare";
import { Calculating } from "./film";
import { Dialog } from "./form";
import { useMissing } from "./hard-errors";
import { leastWait } from "./least-wait";
import { restarted } from "./live";
import type { Saved } from "./notice";
import { saveSettings } from "./settings-save";
import { TrackerName } from "./tracker-names";
import type { OperationError, PlannedChoice, ShadowPlanOutput } from "./types";
import { GO_ACTIVE_WORDS, SWITCH_TO_ACTIVE, countOf, dotJoined, nameAndYear, signedSize, sizeLabel } from "./words";

/** Go Active: the one way from Shadow to Active on every page. The plan is read once it opens. */
export function GoActive({ onClose, onSwitched }: { onClose: () => void; onSwitched?: () => void }) {
  const plan = useLoad(
    "shadow_plan",
    () => leastWait(call<ShadowPlanOutput>("shadow_plan", {})),
    (change) => change.kind === "event" && change.event.name === "release_shadowed",
  );
  const [refused, setRefused] = useState<OperationError>();
  const switchToActive = async (): Promise<Saved> => {
    setRefused(undefined);
    try {
      const saved = await saveSettings({ values: { "server.mode": "active" } });
      if (saved.restarting) await restarted(saved.restart_in ?? 0);
      onSwitched?.();
      onClose();
      return {};
    } catch (error) {
      setRefused(toOperationError(error));
      return false;
    }
  };
  const failed = plan.status === "failed" ? plan.error : refused;
  return (
    <GoActiveDialog plan={plan.status === "ready" ? plan.value : undefined} calculating={plan.status === "loading"} missing={useMissing()} onClose={onClose} onSwitch={switchToActive}>
      {failed && <ErrorBox error={failed} />}
    </GoActiveDialog>
  );
}

/** The dialog alone, drawn from `plan`. */
export function GoActiveDialog(props: { plan?: ShadowPlanOutput; calculating?: boolean; /** What keeps Active from downloading, a sentence each. */ missing?: string[]; onClose: () => void; onSwitch: () => Promise<Saved>; children?: ReactNode }) {
  const { plan, missing = [] } = props;
  return (
    <Dialog label={GO_ACTIVE_WORDS.title} className="go-active" submit={SWITCH_TO_ACTIVE} ready={!!plan} onClose={props.onClose} onSubmit={props.onSwitch} actions={props.children}>
      {props.calculating && <Calculating />}
      {plan && (
        <>
          {missing.length > 0 && (
            <ErrorBox>
              {missing.map((line) => (
                <p key={line}>
                  {line}
                </p>
              ))}
            </ErrorBox>
          )}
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
    { key: "storage", head: GO_ACTIVE_WORDS.storage, figures: [signedSize(storageChange(plan))] },
    ...(plan.trackers.length > 0
      ? [
          {
            key: "trackers",
            head: GO_ACTIVE_WORDS.trackers,
            open: true,
            lines: plan.trackers.map((tracker) => ({
              key: tracker.indexer_id,
              name: <TrackerName id={tracker.indexer_id} />,
              detail: dotJoined([countOf(tracker.count, "download"), sizeLabel(tracker.bytes)]),
            })),
          },
        ]
      : []),
  ];
}

function choiceLine(choice: PlannedChoice) {
  return {
    key: choice.job_id,
    name: dotJoined([nameAndYear(choice.name, choice.year), choice.parts]),
    detail: (
      <>
        <code>{choice.release}</code> · {choice.bytes == null ? GO_ACTIVE_WORDS.unknownSize : sizeLabel(choice.bytes)} · <TrackerName id={choice.indexer_id} />
      </>
    ),
  };
}
