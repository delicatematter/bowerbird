// The one place a Title's page asks what its edits do, and saves them.
import { useRef } from "react";
import { call } from "./api";
import { toOperationError, useLoad } from "./common";
import { freeText } from "./free-text.ts";
import { named } from "./live";
import { changesOf, looksInput, needsProfile, refusedKeys, saveInput, stillRefused, type Refused, type TitleEdits } from "./title-draft";
import type { OperationError, SaveLooks, SaveRefusal, TitleReadOutput, TitleUpdateOutput } from "./types";
import { saveRefusalLine } from "./words";

/** What the Title would look for once `edits` are saved; undefined until its plan answers, or where they decide nothing. */
export function useLooks({ title }: TitleReadOutput, edits: TitleEdits): SaveLooks | null | undefined {
  const input = looksInput(title, edits);
  const loaded = useLoad(
    `title_update:looks:${JSON.stringify(input ?? null)}`,
    async () => (input ? (await call<TitleUpdateOutput>("title_update", input)).looks : null),
    (change) =>
      !!input &&
      ((change.kind === "nudge" && change.nudge.name === "job") ||
        (change.kind === "event" && (named(change.event).titles.includes(title.id) || change.event.name === "config.updated"))),
  );
  return input && loaded.status === "ready" ? loaded.value : undefined;
}

/** A retry may work: only a Save says these. */
const TRANSIENT: SaveRefusal["cause"][] = ["unavailable", "internal"];

const refusals = (edits: TitleEdits, refused: SaveRefusal[]): Refused =>
  Object.fromEntries(refused.flatMap((one) => refusedKeys(edits, one.part).map((key) => [key, freeText(saveRefusalLine(one))])));

/** A refusal about no part of it stands under the first edit. */
const whole = (edits: TitleEdits, { message }: OperationError): Refused => Object.fromEntries(changesOf(edits).slice(0, 1).map((key) => [key, message]));

const planOf = ({ title }: TitleReadOutput, edits: TitleEdits) => call<TitleUpdateOutput>("title_update", { ...saveInput(title, edits), plan: true });

/** What the page says of a Save before it is pressed: what it is refused for, what it searches, and the running downloads it stops or rules out. */
export type Planned = { refused: Refused; /** No answer for the newest edit yet: Save waits, so it does nothing the page has not said. */ asking: boolean } & Pick<TitleUpdateOutput, "search" | "canceled" | "ruled_out">;

const NOTHING_PLANNED: Planned = { refused: {}, asking: false, search: null, canceled: [], ruled_out: [] };

/** What a Save of `edits` would do; while `saving`, as it stood at the press, for its own task would refuse it. */
export function usePlanned(got: TitleReadOutput, edits: TitleEdits, saving: boolean): Planned {
  // With no Profile its line already says Required.
  const asked = changesOf(edits).length > 0 && !needsProfile(got.title, edits);
  const loaded = useLoad(
    `title_update:planned:${asked ? JSON.stringify(saveInput(got.title, edits)) : ""}`,
    async (): Promise<Planned> => {
      if (!asked) return NOTHING_PLANNED;
      try {
        const { refused, search, canceled, ruled_out } = await planOf(got, edits);
        return { asking: false, refused: refusals(edits, refused.filter(({ cause }) => !TRANSIENT.includes(cause))), search, canceled, ruled_out };
      } catch (thrown: unknown) {
        // Unknown is not harmless: it holds Save until an edit or a re-read asks again.
        return { ...NOTHING_PLANNED, refused: whole(edits, toOperationError(thrown)) };
      }
    },
    (change) =>
      asked &&
      ((change.kind === "nudge" && change.nudge.name === "job") ||
        (change.kind === "event" && (named(change.event).titles.includes(got.title.id) || change.event.name === "config.updated"))),
  );
  // Another edit asks again: what stands is kept meanwhile, so nothing jumps.
  const last = useRef<{ of: TitleEdits; planned: Planned }>({ of: {}, planned: NOTHING_PLANNED });
  if (loaded.status === "ready") last.current = { of: edits, planned: loaded.value };
  const { of, planned } = last.current;
  const now = asked ? { ...planned, asking: loaded.status === "loading", refused: stillRefused(planned.refused, of, edits) } : NOTHING_PLANNED;
  const atPress = useRef(now);
  if (!saving) atPress.current = now;
  return atPress.current;
}

/** The files a Save would delete, asked at the press; a refused part refuses it whole. */
export async function planDeletes(got: TitleReadOutput, edits: TitleEdits): Promise<{ deleted: TitleUpdateOutput["deleted"] } | { refused: Refused }> {
  try {
    const { refused, deleted } = await planOf(got, edits);
    return refused.length > 0 ? { refused: refusals(edits, refused) } : { deleted };
  } catch (error: unknown) {
    return { refused: whole(edits, toOperationError(error)) };
  }
}

/** Saves them all or, refused, none. */
export async function saveTitle(got: TitleReadOutput, edits: TitleEdits): Promise<{ saved?: TitleUpdateOutput; refused: Refused }> {
  try {
    return { saved: await call<TitleUpdateOutput>("title_update", saveInput(got.title, edits)), refused: {} };
  } catch (thrown: unknown) {
    // The error is one line for all of them; the plan says which part each is about.
    const refused = await planOf(got, edits).then((plan) => refusals(edits, plan.refused), () => ({}));
    return { refused: Object.keys(refused).length > 0 ? refused : whole(edits, toOperationError(thrown)) };
  }
}
