// The one place a Title's page asks what its edits do, and saves them.
import { call } from "./api";
import { toOperationError } from "./common";
import { changesOf, refusedKeys, saveInput, type EditKey, type TitleEdits } from "./title-draft";
import type { SaveRefusal, TitleGetOutput, TitleSaveOutput } from "./types";
import { saveRefusalWords } from "./words";

/** What the server refused, under the line it was edited on. */
export type Refused = Partial<Record<EditKey, string>>;

const saidOf = (one: SaveRefusal) => {
  const { word, says } = saveRefusalWords(one);
  // A reason that names the word already is not led by it.
  return word && says?.includes(word) ? says : [word, says].filter(Boolean).join(": ");
};

/** What Save would do; a refused part refuses it whole. */
export async function planSave({ title }: TitleGetOutput, edits: TitleEdits): Promise<{ plan?: TitleSaveOutput; refused: Refused }> {
  try {
    const plan = await call<TitleSaveOutput>("title_save", { ...saveInput(title, edits), plan: true });
    const refused = Object.fromEntries(plan.refused.flatMap((one) => refusedKeys(edits, one.part).map((key) => [key, saidOf(one)])));
    return { plan: plan.refused.length > 0 ? undefined : plan, refused };
  } catch (error: unknown) {
    return { refused: whole(edits, error) };
  }
}

/** Saves them all or, refused, none. */
export async function saveTitle({ title }: TitleGetOutput, edits: TitleEdits): Promise<{ saved?: TitleSaveOutput; refused: Refused }> {
  try {
    return { saved: await call<TitleSaveOutput>("title_save", saveInput(title, edits)), refused: {} };
  } catch (error: unknown) {
    return { refused: whole(edits, error) };
  }
}

/** A refusal about no part of it stands under the first edit. */
const whole = (edits: TitleEdits, error: unknown): Refused => Object.fromEntries(changesOf(edits).slice(0, 1).map((key) => [key, toOperationError(error).message]));
