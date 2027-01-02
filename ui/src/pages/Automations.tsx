// Settings > Automations: each in the order they run.
import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ACTIONS, AUTOMATION, automationPage, filledAutomation, importedFrom, inRunOrder, movedAutomations, NEW, opensIn, orderSave, outcomeOf, TRIGGER_WORDS, trimmedForm, type Automation, type AutomationOf } from "../automations";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, type Columns, WHEN_WIDTH } from "../columns";
import { anyLoading, Empty, ErrorBox, ItemTrouble, Loading, readBack, Spinner, toOperationError, useLoad, When, type Loaded } from "../common";
import { DraftProvider, useDraft } from "../fields";
import { freeText, joinedText } from "../free-text";
import { Help } from "../help";
import { configApplied } from "../live";
import { MoveArrows, type Moved } from "../move-arrows";
import { PageHead } from "../page-head";
import { Link, navigate, useCarried } from "../router";
import { RuleIf, RuleThen } from "../rule-words";
import { SavedCheckbox } from "../saved-checkbox";
import { lastWins, saveSettings } from "../settings-save";
import { useSettings } from "../settings";
import { TableRow } from "../table-row";
import { useNames, type Names } from "../tracker-names";
import { at } from "../tree";
import type { AutomationListOutput, ConfigListOutput, Item, LastRun, OperationError, SettingsSaveOutput, Trigger } from "../types";
import { runErrors } from "../words";
import { SettingValues } from "./SettingsBlocks";

/** What Import read, for the add page it opens; the list drops it when it comes back. */
let brought: Automation | undefined;
export const broughtAutomation = () => brought;

const NOT_EXPORTED: OperationError = { kind: "invalid_input", message: freeText("Not an exported automation") };

/** The keys of an exported file that no Automation has, as one in automations.yaml is refused. */
async function unknownKeys(text: string): Promise<OperationError | undefined> {
  const config = [{ kind: AUTOMATION, id: "import", item: JSON.parse(text) as unknown }];
  const { errors } = await call<SettingsSaveOutput>("settings_save", { config, plan: true });
  const unknown = errors.filter((error) => error.cause?.code === "unknown_key");
  return unknown.length > 0 ? { kind: "invalid_input", message: joinedText(unknown.map((error) => joinedText([`\`${error.field}\``, error.message], " ")), "; ") } : undefined;
}

/** Picks the file of an exported Automation and opens the add page for it. */
function Import({ onFailed }: { onFailed: (error: OperationError | undefined) => void }) {
  const file = useRef<HTMLInputElement>(null);
  // The add page is opened once the carry holds, so a newer UI's reload does not drop what it holds.
  const [bringing, setBringing] = useState(false);
  useCarried(bringing);
  useEffect(() => {
    if (bringing) navigate(automationPage(NEW));
    else brought = undefined;
  }, [bringing]);
  const read = async (picked: File | undefined) => {
    onFailed(undefined);
    const text = (await picked?.text()) ?? "";
    const read = importedFrom(text);
    if (picked && !read) return onFailed(NOT_EXPORTED);
    const refused = read && (await unknownKeys(text).catch(toOperationError));
    if (refused) return onFailed(refused);
    brought = read;
    setBringing(read !== undefined);
  };
  return (
    <>
      <ButtonSecondary onClick={() => file.current?.click()}>Import</ButtonSecondary>
      <input
        ref={file}
        type="file"
        accept=".json,application/json"
        hidden
        onChange={(event) => {
          void read(event.target.files?.[0]);
          // The same file picked again is a change too.
          event.target.value = "";
        }}
      />
    </>
  );
}

export const itemsOf = (list: ConfigListOutput): Item[] => list.kinds[0]?.items ?? [];

export const useAutomationItems = () => useLoad(`config_list:${AUTOMATION}`, () => call<ConfigListOutput>("config_list", { kind: AUTOMATION }), configApplied);

export const automationsOf = (items: Item[]): AutomationOf[] => items.flatMap(({ id, item }) => (item !== null && typeof item === "object" ? [{ id, automation: filledAutomation(item) }] : []));

/** Every Automation that reads. */
export function useAutomations(): Loaded<AutomationOf[]> {
  const loaded = useAutomationItems();
  return loaded.status === "ready" ? { ...loaded, value: automationsOf(itemsOf(loaded.value)) } : loaded;
}

/** A Config item's name, an Automation's too. */
export function useItemName(): Names["item"] {
  const names = useNames();
  const automations = useAutomations();
  return (kind, id) => {
    if (kind === AUTOMATION && automations.status === "ready") return automations.value.find((one) => one.id === id)?.automation.name || id;
    return names.item(kind, id);
  };
}

/** Every Automation's last run. One that fails raises a Warning, and a webhook sent after it closes it; no other run says so. */
export const useLastRuns = () =>
  useLoad("automation_list", () => call<AutomationListOutput>("automation_list", {}), (change) => configApplied(change) || (change.kind === "event" && ["warning.raised", "warning.closed"].includes(change.event.name)));

/** When it last ran; nothing before its first run. */
export function LastRunAt({ loading, run }: { loading: boolean; run?: LastRun | null }) {
  if (loading) return <Spinner label="Loading" />;
  return run ? <When at={run.at} /> : null;
}

const COLUMNS: Columns = { name: "automations", widths: ["76px", "164px", "222px", null, "244px", WHEN_WIDTH, "70px"], narrow: ["76px", "150px", "150px", null, "220px", "120px", "70px"] };

export function Automations() {
  const loaded = useAutomationItems();
  const ran = useLastRuns();
  const waits = anyLoading(loaded, ran, useSettings());
  const [failed, setFailed] = useState<OperationError>();
  // A move shows at once, before it is saved.
  const [sent, setSent] = useState<Record<string, unknown>>({});
  const saveOrder = useRef(lastWins((now: AutomationOf[], was) => saveSettings(orderSave(now, was)), readBack));
  const [moving, setMoving] = useState<Moved & { id: string }>();

  const items = loaded.status === "ready" ? itemsOf(loaded.value) : [];
  const automations = inRunOrder(automationsOf(items.map((one) => ({ ...one, item: sent[one.id] ?? one.item }))));
  const broken = items.filter(({ item }) => item === null || typeof item !== "object");
  const runs = new Map(ran.status === "ready" ? ran.value.automations.map((one) => [one.id, one.last_run]) : []);

  const move = (id: string, by: -1 | 1) => {
    const moved = movedAutomations(automations, id, by);
    if (!moved) return undefined;
    return () => {
      setFailed(undefined);
      setSent(Object.fromEntries(moved.map((one) => [one.id, one.automation])));
      setMoving((last) => ({ id, by, n: (last?.n ?? 0) + 1 }));
      saveOrder.current(moved, automations)
        .catch((error: unknown) => setFailed(toOperationError(error)))
        .finally(() => setSent({}));
    };
  };

  const head = (
    <PageHead
      title={
        <>
          Automations <Help tip="automation.order" about="Automations" />
        </>
      }
      actions={
        <>
          <Import onFailed={setFailed} />
          <ButtonPrimary onClick={() => navigate(automationPage(NEW))}>Add automation</ButtonPrimary>
        </>
      }
    />
  );
  if (waits) {
    return (
      <section>
        {head}
        <Loading />
      </section>
    );
  }
  return (
    <section>
      {head}
      {failed && <ErrorBox error={failed} />}
      {ran.status === "failed" && <ErrorBox error={ran.error} />}
      {loaded.status === "failed" ? (
        <ErrorBox error={loaded.error} />
      ) : items.length === 0 ? (
        <Empty title="No automations" />
      ) : (
        <ColumnTable columns={COLUMNS} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Enabled</th>
              <th>Name</th>
              <th>When</th>
              <th>If</th>
              <th>Then</th>
              <th>Last run</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {automations.map(({ id, automation }) => {
              const file = items.find((item) => item.id === id);
              const run = runs.get(id);
              const on = automation.enabled !== false;
              return (
                <TableRow key={id} rowStyle={file?.errors.length ? "invalid" : on ? "plain" : "off"} data-item={`${AUTOMATION}/${id}`} opens>
                  <td data-label="Enabled">
                    <SavedCheckbox on={on} label={`${automation.name} enabled`} onSet={(enabled) => saveSettings({ config: [{ kind: AUTOMATION, id, item: { ...automation, enabled }, was: automation }] })} />
                  </td>
                  <td>
                    <Link to={automationPage(id)}>
                      <span className="row-name">{automation.name}</span>
                    </Link>
                    {file && <ItemTrouble file={file} />}
                  </td>
                  <td data-label="When">
                    {automation.triggers.map((one) => (
                      <TriggerWords key={one} trigger={one} />
                    ))}
                  </td>
                  <Does automation={automation} />
                  <td data-label="Last run">
                    {ran.status !== "failed" && <LastRunAt loading={false} run={run} />}
                    {runErrors(run).length > 0 && <span className="tone-bad"> Failed</span>}
                  </td>
                  <td className="row-actions">
                    <MoveArrows name={automation.name} up={move(id, -1)} down={move(id, 1)} moved={moving?.id === id ? moving : undefined} onFocused={() => setMoving(undefined)} />
                  </td>
                </TableRow>
              );
            })}
            {broken.map((item) => (
              <TableRow key={item.id} rowStyle="invalid">
                <td />
                <td className="row-name">{item.id}</td>
                <td colSpan={5}>
                  <ItemTrouble file={item} />
                </td>
              </TableRow>
            ))}
          </tbody>
        </ColumnTable>
      )}
      <DraftProvider inHead>
        <CleanupSettings />
      </DraftProvider>
    </section>
  );
}

const AUTO_APPROVE = "cleanup.auto_approve.enabled";

/** What happens to what Mark for cleanup marked. */
function CleanupSettings() {
  const loaded = useSettings();
  const draft = useDraft();
  const enabled = draft.settings[AUTO_APPROVE] ?? (loaded.status === "ready" && at(loaded.value.values, AUTO_APPROVE));
  return (
    <>
      <SettingValues page="automations" only={["cleanup.free_space_below", "cleanup.delete_at_most"]} title="Cleanup" add={draft.bar} />
      <SettingValues page="automations" only={[AUTO_APPROVE, ...(enabled ? ["cleanup.auto_approve.after"] : [])]} title="Auto-approve" />
      {draft.failed && <ErrorBox error={draft.failed} />}
    </>
  );
}

/** A trigger in words, over its name. */
const TriggerWords = ({ trigger }: { trigger: Trigger }) => (
  <div>
    {TRIGGER_WORDS[trigger]}
    <code className="cell-note">{trigger}</code>
  </div>
);

/** If and Then in words, or Code; with its description in If. */
function Does({ automation }: { automation: Automation }) {
  const { description } = automation;
  if (opensIn(automation) === "code") {
    return (
      <td colSpan={2} data-label="If">
        <span className="media-line">
          <span className="pill">Code</span>
          {description && <span className="tone-info">{description}</span>}
        </span>
      </td>
    );
  }
  const { actions, ...rule } = trimmedForm(automation);
  return (
    <>
      <td data-label="If">
        <RuleIf rule={rule} />
        {description && <span className="cell-note">{description}</span>}
      </td>
      <td data-label="Then">
        <RuleThen rule={actions ?? {}} webhook={actions?.webhook_send && <span className="tone-info">{ACTIONS.webhook_send}</span>} />
      </td>
    </>
  );
}

type Did = Omit<ReturnType<typeof outcomeOf>, "webhook">;

export const isNothing = ({ tag_add, tag_remove, too_long, cleanup_mark }: Did) => tag_add.length + tag_remove.length + too_long.length === 0 && !cleanup_mark;

/** What an event's actions come to: "Add Tag kids", "Nothing". */
export function Outcome({ outcome }: { outcome: Did }) {
  if (isNothing(outcome)) return <span className="tone-info">Nothing</span>;
  return <RuleThen rule={outcome} />;
}
