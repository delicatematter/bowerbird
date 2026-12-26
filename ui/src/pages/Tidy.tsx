// Tidy: what its rules list to delete, Make room, and the rules, a tab each at `/tidy`.
import { useState, type ReactNode } from "react";
import { ApiError, call } from "../api";
import { BinButton } from "../bin";
import { ButtonDanger, ButtonPrimary, ButtonSecondary } from "../button";
import { Checkbox } from "../checkbox";
import { ColumnTable, Th, type Columns } from "../columns";
import { Empty, ErrorBox, ItemTrouble, KindMark, Loading, readBack, Spinner, toOperationError, useAction, useLoad, useSettled } from "../common";
import { AskDelete } from "../delete";
import { same } from "../draft";
import { FieldError, UnitInput, useLeaveGuard } from "../fields";
import { FormHold, useRefusal } from "../form-hold";
import { HitAndRuns } from "../hit-and-runs";
import { useNow, type LiveMessage } from "../live";
import { ListHead, PageHead } from "../page-head";
import { Link, navigate, redirect, useLocation } from "../router";
import { SaveCancel } from "../save-cancel";
import { SavedCheckbox } from "../saved-checkbox";
import { Segment, Segmented } from "../segmented";
import { useSettings } from "../settings";
import { refusedFields, saveSettings } from "../settings-save";
import { TableRow } from "../table-row";
import { RuleIf } from "../tag-rule-words";
import { type TagRule } from "../tag-rules";
import {
  bytesOf,
  DELETES_WORDS,
  diskWords,
  goesWords,
  KEEP_TAG,
  leftOutWords,
  listedTitles,
  roomRows,
  TIDY_RULE,
  rulesOf,
  TIDY_TABS,
  tidyAddress,
  tidyTab,
  titlesAndSize,
  unusedWords,
  listedDay,
  type TidyRuleOf,
  type TidyTab,
  type TidyTitle,
} from "../tidy";
import { TidyRuleDialog, useTidyRules } from "../tidy-rule-dialog";
import type { AddedChange, Item, OperationError, RuleList, TaskAddOutput, TidyGetOutput, TidySettings } from "../types";
import { GB, spanUnit, TITLES, unitWords, type Unit } from "../units";
import { countOf, NOT_SET, sizeBytes, sizeLabel } from "../words";

const TAB_WORDS: Record<TidyTab, string> = { delete: "To delete", room: "Make room", rules: "Rules" };

/** What changes the lists: a Title, its files or Tags, a rule, a play read, a deletion queued or ended. */
const tidyChanged = (change: LiveMessage) =>
  change.kind === "event" ? change.event.name !== "feed_gap" : change.kind === "nudge" && ["task", "schedule"].includes(change.nudge.name);

export function Tidy() {
  const { query } = useLocation();
  const tab = tidyTab(query);
  const got = useLoad("tidy_get", () => call<TidyGetOutput>("tidy_get", {}), tidyChanged);
  const kept = useTidyRules();
  const settings = useSettings();
  const failed = [got, kept, settings].find((loaded) => loaded.status === "failed");
  const items = kept.status === "ready" ? (kept.value.kinds[0]?.items ?? []) : [];
  const rules = kept.status === "ready" ? rulesOf(kept.value) : [];
  const ready = got.status === "ready" && kept.status === "ready" && settings.status === "ready";
  const frame: Frame = {
    tabs: (
      <Segmented label="Tidy">
        {TIDY_TABS.map((one) => (
          <Segment key={one} on={one === tab} count={!ready || one === "room" ? undefined : one === "delete" ? got.value.titles : rules.length} onClick={() => redirect(tidyAddress(one))}>
            {TAB_WORDS[one]}
          </Segment>
        ))}
      </Segmented>
    ),
  };
  if (!ready) return <Page {...frame}>{failed?.status === "failed" ? <ErrorBox error={failed.error} /> : <Loading />}</Page>;
  const limit = settings.value.values.tidy as TidySettings;
  if (tab === "room") return <MakeRoom frame={frame} disks={got.value.disks} />;
  if (tab === "rules") return <Rules frame={frame} items={items} rules={rules} lists={got.value.rules} />;
  return <ToDeleteTab frame={frame} got={got.value} rules={rules} limit={limit} />;
}

type Frame = { tabs: ReactNode };

/** The page's head over one tab. `beside`: at the end of the tabs' line. */
function Page({ tabs, summary, actions, beside, children }: Frame & { summary?: ReactNode; actions?: ReactNode; beside?: ReactNode; children: ReactNode }) {
  return (
    <section>
      <PageHead
        title="Tidy"
        summary={summary}
        actions={
          <>
            {actions}
            <ButtonSecondary onClick={() => navigate("/")}>Back to Library</ButtonSecondary>
          </>
        }
        tabs={
          beside ? (
            <div className="tidy-tabs">
              {tabs}
              {beside}
            </div>
          ) : (
            tabs
          )
        }
      />
      {children}
    </section>
  );
}

const TitleCell = ({ title }: { title: TidyTitle }) => (
  <span className="tidy-title">
    <KindMark kind={title.kind} />
    <span>
      <Link to={`/titles/${title.title_id}`}>{title.name}</Link>
      {title.year != null && <span className="tone-info"> {title.year}</span>}
    </span>
  </span>
);

/** A Title's tick, a spinner while its deletion waits or runs. */
function Tick({ title, on, onChange }: { title: TidyTitle; on: boolean; onChange: (on: boolean) => void }) {
  return <td>{title.deleting ? <Spinner label={`Deleting ${title.name}`} /> : <Checkbox type="inside-table-row" on={on} label={title.name} onChange={onChange} />}</td>;
}

/** Tags it `keep`, so no rule lists it again. */
function Keep({ title }: { title: TidyTitle }) {
  const action = useAction();
  return (
    <>
      {action.pending && <Spinner />}
      <ButtonSecondary label={`Keep ${title.name}`} disabled={action.pending || title.deleting} onClick={() => void action.run(() => call("title_update", { title_id: title.title_id, tags_added: [KEEP_TAG] }))}>
        Keep
      </ButtonSecondary>
      {action.error && <ErrorBox error={action.error} />}
    </>
  );
}

const deletionOf = (title: TidyTitle): AddedChange => ({ kind: "title.tidy", title_id: title.title_id });

/** The red button for the ticked Titles, which asks with each one's size. */
function DeleteTicked({ titles, onDeleted }: { titles: TidyTitle[]; onDeleted: () => void }) {
  const what = countOf(titles.length, "Title");
  const remove = async () => {
    const { items } = await call<TaskAddOutput>("task_add", { changes: titles.map(deletionOf) });
    const refused = items.flatMap(({ refused }, at) => (refused === null ? [] : [`${titles[at].name}: ${refused}`]));
    await readBack();
    if (refused.length > 0) throw new ApiError({ kind: "invalid_input", message: refused.join("; ") });
    onDeleted();
  };
  // Read before the dialog opens, so nothing in it moves. Without an answer the dialog opens all the same.
  const [warned, setWarned] = useState<string[]>([]);
  const [asking, setAsking] = useState(false);
  const open = async (ask: () => void) => {
    setAsking(true);
    const plan = await call<TaskAddOutput>("task_add", { changes: titles.map(deletionOf), plan: true }).catch(() => undefined);
    setWarned(plan?.items.flatMap((one) => one.hit_and_run ?? []) ?? []);
    setAsking(false);
    ask();
  };
  return (
    <AskDelete
      what={what}
      onDelete={remove}
      button={(ask) => (
        <>
          {asking && <Spinner />}
          <ButtonDanger disabled={asking} onClick={() => void open(ask)}>{`Delete ${what}`}</ButtonDanger>
        </>
      )}
    >
      <div className="cell-lines">
        {titles.map((title) => (
          <div key={title.title_id}>
            {title.name} <span className="tone-info">{sizeLabel(title.bytes)}</span>
          </div>
        ))}
      </div>
      <p>{sizeLabel(bytesOf(titles))} in all</p>
      <HitAndRuns lines={warned} />
    </AskDelete>
  );
}

// ---- To delete

const LISTED: Columns = { name: "tidy-listed", widths: ["52px", null, "190px", "150px", "120px", "300px", "116px"], narrow: ["44px", null, "110px", "110px", "90px", "150px", "96px"] };

function ToDeleteTab({ frame, got, rules, limit }: { frame: Frame; got: TidyGetOutput; rules: TidyRuleOf[]; limit: TidySettings }) {
  const [ticked, setTicked] = useState<string[]>([]);
  const now = useNow();
  const listed = listedTitles(got);
  const picked = ticked.flatMap((id) => listed.get(id) ?? []).filter((title) => !title.deleting);
  const tick = (id: string) => (on: boolean) => setTicked((now) => (on ? [...now, id] : now.filter((one) => one !== id)));
  const groups = rules.flatMap(({ id, rule }) => {
    const list = got.rules.find((one) => one.rule_id === id);
    return list && list.titles.length > 0 ? [{ id, rule, titles: list.titles }] : [];
  });
  return (
    <Page
      {...frame}
      summary={got.titles > 0 && titlesAndSize(got.titles, got.bytes)}
      actions={picked.length > 0 && <DeleteTicked titles={picked} onDeleted={() => setTicked([])} />}
      beside={<Limit saved={limit} />}
    >
      {groups.length === 0 && <Empty title={rules.length === 0 ? "No rules" : "No Titles to delete"} />}
      {groups.map(({ id, rule, titles }) => {
        const goes = titles.map((title) => goesWords(title, rule.delete, limit));
        return (
          <div key={id}>
            <ListHead
              title={
                <>
                  {rule.name}
                  <span className="type-body tone-info">{DELETES_WORDS[rule.delete]}</span>
                </>
              }
            />
            <ColumnTable columns={LISTED} className="stack">
              <thead>
                <TableRow rowStyle="head">
                  <th />
                  <th>Title</th>
                  <th>Watched</th>
                  <th>Arrived</th>
                  <th className="num">Size</th>
                  <th>{goes.some(({ words }) => words) && "Deletion"}</th>
                  <th />
                </TableRow>
              </thead>
              <tbody>
                {titles.map((title, at) => {
                  const on = ticked.includes(title.title_id);
                  return (
                    <TableRow key={title.title_id} rowStyle="plain" opens={title.deleting ? undefined : () => tick(title.title_id)(!on)}>
                      <Tick title={title} on={on} onChange={tick(title.title_id)} />
                      <td>
                        <TitleCell title={title} />
                      </td>
                      <td data-label="Watched">{title.watched_at ? listedDay(title.watched_at, now) : title.watched === null ? "" : "Never"}</td>
                      <td className="tone-info" data-label="Arrived">
                        {title.arrived_at && listedDay(title.arrived_at, now)}
                      </td>
                      <td className="num" data-label="Size">
                        {sizeLabel(title.bytes)}
                      </td>
                      <td className={goes[at].info ? "tone-info" : undefined}>{goes[at].words}</td>
                      <td className="row-actions">
                        <Keep title={title} />
                      </td>
                    </TableRow>
                  );
                })}
              </tbody>
            </ColumnTable>
          </div>
        );
      })}
    </Page>
  );
}

const A_SIZE = "A size, over 0";

/** `known` is what the page refuses itself, `refused` what the server did. */
function RefusingInput({ known, refused, ...input }: { label: string; unit: Unit; stored: string | null; placeholder?: string; autoFocus?: boolean; known?: string; refused?: string; onChange: (stored: string | undefined) => void }) {
  const [shown, leave] = useRefusal(known, input.stored);
  const reason = shown ?? refused;
  return (
    <span className="tidy-field" onBlur={leave}>
      <UnitInput {...input} invalid={!!reason} />
      {reason && <FieldError>{reason}</FieldError>}
    </span>
  );
}

/** How much all rules together delete by themselves. */
function Limit({ saved }: { saved: TidySettings }) {
  const [draft, setDraft] = useState<{ now: TidySettings; from: TidySettings }>();
  const [refused, setRefused] = useState<{ field: string; message: string }[]>([]);
  const [failed, setFailed] = useState<OperationError>();
  const now = draft?.now ?? saved;
  const leaving = useLeaveGuard(draft !== undefined);
  const clear = () => {
    setRefused([]);
    setFailed(undefined);
  };
  const edit = (change: Partial<TidySettings>) => {
    const from = draft?.from ?? saved;
    const next = { ...now, ...change };
    clear();
    setDraft(same(next, from) ? undefined : { now: next, from });
  };
  const refusal = (key: keyof TidySettings) => refused.find(({ field }) => field === `tidy.${key}`)?.message;
  const save = async () => {
    if (!draft) return true;
    const edited = (Object.keys(draft.now) as (keyof TidySettings)[]).filter((key) => draft.now[key] !== draft.from[key]);
    const keyed = (limit: TidySettings) => Object.fromEntries(edited.map((key) => [`tidy.${key}`, limit[key]]));
    try {
      await saveSettings({ values: keyed(draft.now), was: keyed(draft.from) });
      await readBack();
      setDraft(undefined);
      return true;
    } catch (thrown) {
      const fields = refusedFields(thrown);
      setRefused(fields);
      if (fields.length === 0) setFailed(toOperationError(thrown));
      return false;
    }
  };
  return (
    <div className={draft ? "tidy-limit changed" : "tidy-limit"}>
      <FormHold>
      {leaving}
      <span className="tidy-line">
        Rules delete by themselves up to
        <RefusingInput
          placeholder={NOT_SET}
          label="Most size"
          unit={GB}
          stored={now.limit_size}
          known={now.limit_size !== null && !sizeBytes(now.limit_size) ? A_SIZE : undefined}
          refused={refusal("limit_size")}
          onChange={(size) => edit({ limit_size: size ?? null })}
        />
        and
        <RefusingInput
          placeholder={NOT_SET}
          label="Most Titles"
          unit={TITLES}
          stored={now.limit_titles === null ? null : String(now.limit_titles)}
          known={now.limit_titles !== null && !(Number.isInteger(now.limit_titles) && now.limit_titles > 0) ? "A whole number, at least 1" : undefined}
          refused={refusal("limit_titles")}
          // What is no number stays as typed, and is refused.
          onChange={(titles) => edit({ limit_titles: titles === undefined ? null : ((Number.isNaN(Number(titles)) ? titles : Number(titles)) as number) })}
        />
        a
        <select aria-label="Every" value={now.limit_every} onChange={(event) => edit({ limit_every: event.target.value as TidySettings["limit_every"] })}>
          <option value="day">day</option>
          <option value="week">week</option>
        </select>
        <SaveCancel
          idle={!draft}
          onSave={save}
          onCancel={() => {
            setDraft(undefined);
            clear();
          }}
        />
      </span>
      {failed && <ErrorBox error={failed} />}
      </FormHold>
    </div>
  );
}

// ---- Make room

const ROOM: Columns = { name: "tidy-room", widths: ["52px", null, "300px", "120px", "150px", "116px"], narrow: ["44px", null, "190px", "90px", "110px", "96px"] };

function MakeRoom({ frame, disks }: { frame: Frame; disks: TidyGetOutput["disks"] }) {
  const { query } = useLocation();
  const size = query.get("size") ?? "";
  const disk = disks.find((one) => one.media_path_ids.includes(query.get("disk") ?? "")) ?? disks[0];
  const at = disk?.media_path_ids[0];
  const set = (change: { size?: string; disk?: string }) => {
    const next = new URLSearchParams(query);
    for (const [key, value] of Object.entries(change)) value ? next.set(key, value) : next.delete(key);
    redirect(`${tidyAddress("room").split("?")[0]}?${next}`);
  };
  const bytes = sizeBytes(useSettled(size)) ?? 0;
  const asked = `${at}:${bytes}`;
  const got = useLoad(`tidy_get:room:${asked}`, async () => (at ? (await call<TidyGetOutput>("tidy_get", { media_path_id: at, bytes })).room : undefined), tidyChanged);
  // Ticks a person changed, dropped with another question.
  const [changed, setChanged] = useState<{ asked: string; ticks: Record<string, boolean> }>({ asked, ticks: {} });
  const ticks = changed.asked === asked ? changed.ticks : {};
  const tick = (id: string) => (on: boolean) => setChanged({ asked, ticks: { ...ticks, [id]: on } });
  const now = useNow();
  const room = got.status === "ready" ? got.value : undefined;
  const rows = roomRows(room?.titles ?? [], (title) => !title.deleting && (ticks[title.title_id] ?? title.recommended));
  const picked = rows.filter((row) => row.on).map((row) => row.title);
  return (
    <Page {...frame} actions={picked.length > 0 && <DeleteTicked titles={picked} onDeleted={() => setChanged({ asked, ticks: {} })} />}>
      {!disk ? (
        <Empty title="No Media paths" />
      ) : (
        <>
          <div className="tidy-line tidy-room">
            Clear
            <RefusingInput label="Room to clear" unit={GB} stored={size} autoFocus={size === ""} known={size !== "" && !sizeBytes(size) ? A_SIZE : undefined} onChange={(next) => set({ size: next ?? "" })} />
            on {disk.media_path_ids.length === 1 && disks.length === 1 ? "Media path" : "Media paths"}
            {disks.length === 1 ? (
              <b>{disk.media_path_ids.join(", ")}</b>
            ) : (
              <select aria-label="Media paths" value={at} onChange={(event) => set({ disk: event.target.value })}>
                {disks.map(({ media_path_ids: ids }) => (
                  <option key={ids[0]} value={ids[0]}>
                    {ids.length > 1 ? `${ids[0]} and ${ids.length - 1} more` : ids[0]}
                  </option>
                ))}
              </select>
            )}
            <span className="tidy-end tone-info">{diskWords(disk, bytesOf(picked))}</span>
          </div>
          {got.status === "failed" && <ErrorBox error={got.error} />}
          {got.status === "loading" && <Loading />}
          {room && rows.length === 0 && <Empty title="No Titles to delete" />}
          {rows.length > 0 && (
            <ColumnTable columns={ROOM} className="stack">
              <thead>
                <TableRow rowStyle="head">
                  <th />
                  <th>Title</th>
                  <th>Watched or added</th>
                  <th className="num">Size</th>
                  <th className="num">Adds up to</th>
                  <th />
                </TableRow>
              </thead>
              <tbody>
                {rows.map(({ title, on, adds }) => (
                  <TableRow key={title.title_id} rowStyle={title.recommended ? "recommended" : "plain"} opens={title.deleting ? undefined : () => tick(title.title_id)(!on)}>
                    <Tick title={title} on={on} onChange={tick(title.title_id)} />
                    <td>
                      <TitleCell title={title} />
                    </td>
                    <td data-label="Watched or added">{unusedWords(title, now)}</td>
                    <td className="num" data-label="Size">
                      {sizeLabel(title.bytes)}
                    </td>
                    <td className="num" data-label="Adds up to">
                      {adds !== undefined && sizeLabel(adds)}
                    </td>
                    <td className="row-actions">
                      <Keep title={title} />
                    </td>
                  </TableRow>
                ))}
                {room && <More count={room.more} />}
              </tbody>
            </ColumnTable>
          )}
          {room && room.left_out.length > 0 && (
            <>
              <ListHead title="Left out" />
              <ColumnTable columns={ROOM} className="stack">
                <thead>
                  <TableRow rowStyle="head">
                    <th />
                    <th>Title</th>
                    <th>Reason</th>
                    <th className="num">Size</th>
                    <th />
                    <th />
                  </TableRow>
                </thead>
                <tbody>
                  {room.left_out.map((title) => (
                    <TableRow key={title.title_id} rowStyle="off" opens>
                      <td />
                      <td>
                        <TitleCell title={title} />
                      </td>
                      <td data-label="Reason">{leftOutWords(title, now)}</td>
                      <td className="num" data-label="Size">{sizeLabel(title.bytes)}</td>
                      <td />
                      <td />
                    </TableRow>
                  ))}
                  <More count={room.left_out_more} />
                </tbody>
              </ColumnTable>
            </>
          )}
        </>
      )}
    </Page>
  );
}

const More = ({ count }: { count: number }) =>
  count > 0 && (
    <TableRow rowStyle="plain">
      <td />
      <td className="tone-info" colSpan={5}>
        and {countOf(count, "more Title")}
      </td>
    </TableRow>
  );

// ---- Rules

const RULES: Columns = { name: "tidy-rules", widths: ["230px", null, "350px", "120px", "100px", "120px"], narrow: ["150px", null, "210px", "96px", "84px", "110px"] };

function Rules({ frame, items, rules, lists }: { frame: Frame; items: Item[]; rules: TidyRuleOf[]; lists: RuleList[] }) {
  const [open, setOpen] = useState<{ of?: TidyRuleOf }>();
  const broken = items.filter(({ item }) => item === null || typeof item !== "object");
  return (
    <Page
      {...frame}
      actions={
        <ButtonPrimary label="Add rule" onClick={() => setOpen({})}>
          Add
        </ButtonPrimary>
      }
    >
      {items.length === 0 ? (
        <Empty title="No rules" />
      ) : (
        <ColumnTable columns={RULES} className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <Th tip="tidy.if">If</Th>
              <th>Deletes</th>
              <th className="num">Titles</th>
              <th>Enabled</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {rules.map((of) => {
              const { id, rule } = of;
              const file = items.find((item) => item.id === id);
              return (
                <TableRow key={id} rowStyle={file?.errors.length ? "invalid" : "plain"} data-item={`${TIDY_RULE}/${id}`} opens={() => setOpen({ of })}>
                  <td>
                    <span className="row-name">{rule.name}</span>
                    {file && <ItemTrouble file={file} />}
                  </td>
                  <td data-label="If">
                    <RuleIf rule={rule as TagRule} />
                  </td>
                  <td data-label="Deletes">
                    {DELETES_WORDS[rule.delete]}
                    {rule.delete !== "asks_first" && <span className="tone-info"> after {unitWords(rule.delete_after, spanUnit("d"))}</span>}
                  </td>
                  <td className="num" data-label="Titles">
                    <MatchesCell list={lists.find((one) => one.rule_id === id)} />
                  </td>
                  <td data-label="Enabled">
                    <SavedCheckbox on={rule.enabled} label={`${rule.name} enabled`} onSet={(enabled) => saveSettings({ config: [{ kind: TIDY_RULE, id, item: { ...rule, enabled }, was: rule }] })} />
                  </td>
                  <td className="row-actions">
                    <ButtonSecondary label={`Edit ${rule.name}`} onClick={() => setOpen({ of })}>
                      Edit
                    </ButtonSecondary>
                    <RemoveRule id={id} name={rule.name} />
                  </td>
                </TableRow>
              );
            })}
            {broken.map((item) => (
              <TableRow key={item.id} rowStyle="invalid">
                <td className="row-name">{item.id}</td>
                <td colSpan={4}>
                  <ItemTrouble file={item} />
                </td>
                <td className="row-actions">
                  <RemoveRule id={item.id} name={item.id} />
                </td>
              </TableRow>
            ))}
          </tbody>
        </ColumnTable>
      )}
      {open && <TidyRuleDialog of={open.of} others={rules.filter((one) => one.id !== open.of?.id)} onClose={() => setOpen(undefined)} />}
    </Page>
  );
}

const RemoveRule = ({ id, name }: { id: string; name: string }) => <BinButton what={`rule ${name}`} onDelete={() => saveSettings({ config: [{ kind: TIDY_RULE, id, item: null }] }).then(readBack)} />;

/** Nothing for a rule that is off, whose list is not made. */
function MatchesCell({ list }: { list: RuleList | undefined }) {
  if (!list) return null;
  return list.plays_missing ? <span className="tone-attention">Plays not read</span> : <>{list.matches}</>;
}
