// One Tidy rule in a dialog: its name, what it tests, who deletes, and what it matches. Save saves it.
import { useEffect, useState } from "react";
import { ErrorBox, readBack, Spinner, toOperationError, useLoad } from "./common";
import { call } from "./api";
import { same } from "./draft";
import { FieldError, UnitInput } from "./fields";
import { Dialog } from "./form";
import { useRefusal } from "./form-hold";
import { Segment, Segmented } from "./segmented";
import { configApplied } from "./live";
import { refusedFields, saveSettings } from "./settings-save";
import { Conditions, Part, typingPause } from "./tag-rule-dialog";
import { newSetId } from "./tag-rules";
import { DELETES_WORDS, isWholeRule, NEW_TIDY_RULE, TIDY_RULE, type TidyRuleOf } from "./tidy";
import type { ConfigListOutput, Matches, OperationError, SaveFieldError, TidyDelete, TidyGetOutput, TidyRule } from "./types";
import { spanUnit } from "./units";
import { countOf, REQUIRED, sizeLabel } from "./words";

export const useTidyRules = () => useLoad(`config_list:${TIDY_RULE}`, () => call<ConfigListOutput>("config_list", { kind: TIDY_RULE }), configApplied);

const NAME_TAKEN = "Another rule has this name";

const trimmed = (rule: TidyRule): TidyRule => ({ ...rule, name: rule.name.trim() });

export function TidyRuleDialog({ of, others, onClose }: { of?: TidyRuleOf; others: TidyRuleOf[]; onClose: () => void }) {
  const from = of?.rule ?? NEW_TIDY_RULE;
  const [edited, setEdited] = useState<TidyRule>(from);
  const [refused, setRefused] = useState<SaveFieldError[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const edit = (change: Partial<TidyRule>) => {
    setRefused([]);
    setFailed(undefined);
    setEdited((now) => ({ ...now, ...change }));
  };
  const name = edited.name.trim();
  const nameTaken = others.some((one) => one.rule.name === name);
  const [nameRefused, leaveName] = useRefusal(name === "" ? REQUIRED : nameTaken ? NAME_TAKEN : undefined, edited.name);
  const whole = isWholeRule(edited);
  const id = of?.id ?? newSetId(name, others.map((one) => one.id));
  const matched = useMatches(edited, whole);
  const errors = [...matched.refused, ...refused];
  const refusedAt = (field: string) => errors.filter((error) => error.field === field || error.field.startsWith(`${field}.`));
  const unplaced = errors.filter((error) => !/^(conditions\.\d+|delete_after)/.test(error.field));
  const save = async () => {
    try {
      await saveSettings({ config: [{ kind: TIDY_RULE, id, item: trimmed(edited), ...(of && { was: of.rule }) }] });
      await readBack();
      onClose();
      return true;
    } catch (thrown) {
      const fields = refusedFields(thrown);
      setRefused(fields);
      if (fields.length === 0) setFailed(toOperationError(thrown));
      return false;
    }
  };
  return (
    <Dialog
      label={of?.rule.name ?? "Add rule"}
      className="rule-dialog"
      submit="Save"
      ready={whole && name !== "" && !nameTaken && errors.length === 0 && !same(trimmed(edited), from)}
      dirty={!same(trimmed(edited), from)}
      actions={failed && <ErrorBox error={failed} />}
      onSubmit={save}
      onClose={onClose}
    >
      <Part word="Name">
        <input type="text" aria-label="Name" autoFocus={!of} value={edited.name} aria-invalid={!!nameRefused || undefined} onBlur={leaveName} onChange={(event) => edit({ name: event.target.value })} />
        {nameRefused && <FieldError>{nameRefused}</FieldError>}
      </Part>
      <Part word="If">
        <Conditions tidy match={edited.match} conditions={edited.conditions} onChange={(change) => edit(change as Partial<TidyRule>)} refusedAt={(at) => refusedAt(`conditions.${at}`)} />
      </Part>
      <Part word="Delete">
        <Segmented label="Who deletes" radio>
          {(Object.keys(DELETES_WORDS) as TidyDelete[]).map((one) => (
            <Segment key={one} on={edited.delete === one} onClick={() => edit({ delete: one })}>
              {DELETES_WORDS[one]}
            </Segment>
          ))}
        </Segmented>
        {edited.delete !== "asks_first" && (
          <span className="tidy-line">
            After
            <UnitInput label="After" unit={spanUnit("d")} stored={edited.delete_after} byDefault={NEW_TIDY_RULE.delete_after} required onChange={(after) => edit({ delete_after: after ?? NEW_TIDY_RULE.delete_after })} />
            under To delete
          </span>
        )}
        {refusedAt("delete_after").map((error) => (
          <FieldError key={error.field}>{error.message}</FieldError>
        ))}
        {unplaced.map((error) => (
          <FieldError key={error.field}>{error.message}</FieldError>
        ))}
      </Part>
      <Part word="Matches">
        <span className="rule-matches" aria-live="polite">
          {matched.error ? <ErrorBox error={matched.error} /> : matched.matches ? matchesWords(matched.matches) : matched.asking && <Spinner />}
        </span>
      </Part>
    </Dialog>
  );
}

/** "4 Titles, 151 GB: Heat, Alien, Dune and 1 more". */
function matchesWords({ titles, bytes, names }: Matches): string {
  if (titles === 0) return countOf(0, "Title");
  const more = titles - names.length;
  return `${countOf(titles, "Title")}, ${sizeLabel(bytes)}: ${names.join(", ")}${more > 0 ? ` and ${more} more` : ""}`;
}

type Matched = { asking?: boolean; matches?: Matches; refused: SaveFieldError[]; error?: OperationError };

/** What `rule` matches now. A plan of its save says first which value is refused. */
function useMatches(rule: TidyRule, whole: boolean): Matched {
  const [matched, setMatched] = useState<Matched>({ refused: [] });
  // Its name and who deletes change no match.
  const asked = JSON.stringify({ ...NEW_TIDY_RULE, name: "matches", match: rule.match, conditions: rule.conditions, delete_after: rule.delete_after });
  useEffect(() => {
    setMatched({ asking: whole, refused: [] });
    if (!whole) return;
    let stale = false;
    const say = (next: Matched) => !stale && setMatched(next);
    const item = JSON.parse(asked) as TidyRule;
    const timer = setTimeout(() => {
      saveSettings({ config: [{ kind: TIDY_RULE, id: "matches", item }], plan: true })
        .then(() => call<TidyGetOutput>("tidy_get", { rule: item }))
        .then(
          ({ matches }) => say({ matches: matches ?? undefined, refused: [] }),
          (thrown: unknown) => {
            const refused = refusedFields(thrown);
            say(refused.length > 0 ? { refused } : { refused, error: toOperationError(thrown) });
          },
        );
    }, typingPause);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [asked, whole]);
  return matched;
}
