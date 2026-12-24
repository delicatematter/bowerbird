// The one place a Title's page asks what its edits do, and saves them.
import { call } from "./api";
import { toOperationError, useLoad } from "./common";
import { named } from "./live";
import { changesOf, looksInput, refusedKeys, saveInput, type EditKey, type TitleEdits } from "./title-draft";
import type { SaveLooks, SaveRefusal, TitleReadOutput, TitleUpdateOutput } from "./types";
import { saveRefusalWords } from "./words";

/** What the server refused, under the line it was edited on. */
export type Refused = Partial<Record<EditKey, string>>;

const saidOf = (one: SaveRefusal) => {
  const { word, says } = saveRefusalWords(one);
  // A reason that names the word already is not led by it.
  return word && says?.includes(word) ? says : [word, says].filter(Boolean).join(": ");
};

/** What Save would do; a refused part refuses it whole. */
export async function planSave({ title }: TitleReadOutput, edits: TitleEdits): Promise<{ plan?: TitleUpdateOutput; refused: Refused }> {
  try {
    const plan = await call<TitleUpdateOutput>("title_update", { ...saveInput(title, edits), plan: true });
    const refused = Object.fromEntries(plan.refused.flatMap((one) => refusedKeys(edits, one.part).map((key) => [key, saidOf(one)])));
    return { plan: plan.refused.length > 0 ? undefined : plan, refused };
  } catch (error: unknown) {
    return { refused: whole(edits, error) };
  }
}

/** What the Title would look for once `edits` are saved; undefined until its plan answers, or where they decide nothing. */
export function useLooks({ title }: TitleReadOutput, edits: TitleEdits): SaveLooks | null | undefined {
  const input = looksInput(title, edits);
  const loaded = useLoad(
    `title_update:looks:${JSON.stringify(input ?? null)}`,
    async () => (input ? (await call<TitleUpdateOutput>("title_update", input)).looks : null),
    (change) =>
      !!input &&
      ((change.kind === "nudge" && change.nudge.name === "job") ||
        (change.kind === "event" && (named(change.event).titles.includes(title.id) || change.event.name === "config_applied"))),
  );
  return input && loaded.status === "ready" ? loaded.value : undefined;
}

/** Saves them all or, refused, none. */
export async function saveTitle({ title }: TitleReadOutput, edits: TitleEdits): Promise<{ saved?: TitleUpdateOutput; refused: Refused }> {
  try {
    return { saved: await call<TitleUpdateOutput>("title_update", saveInput(title, edits)), refused: {} };
  } catch (error: unknown) {
    return { refused: whole(edits, error) };
  }
}

/** A refusal about no part of it stands under the first edit. */
const whole = (edits: TitleEdits, error: unknown): Refused => Object.fromEntries(changesOf(edits).slice(0, 1).map((key) => [key, toOperationError(error).message]));
