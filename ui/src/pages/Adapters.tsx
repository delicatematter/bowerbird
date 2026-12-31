// Settings > Trackers, under the Adapters headline: every Adapter in the same rows; a row opens its page.
import { ColumnTable, Th } from "../columns";
import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { ButtonPrimary } from "../button";
import { Help } from "../help";
import { BinButton } from "../bin";
import { ListHead } from "../page-head";
import { anyLoading, ErrorBox, ItemTrouble, Loading, toOperationError } from "../common";
import { FieldKey } from "../fields";
import { Dialog } from "../form";
import { saveSettings } from "../settings-save";
import { Named, TrackerNames, namesOf, useAdapterList, useTrackerList } from "../tracker-names";
import type { AdapterContractOutput, Item, ListedAdapter, OperationError, ShippedAdapter } from "../types";
import { adapterCheckWords, adapterSavedWords, pillClass } from "../words";
import { RemoveItem, useSettings } from "./SettingsBlocks";
import { ADAPTERS_LIST, Trackers, TrackersHead, trackerPage, useConfigList, useFeeds } from "./Trackers";
import { ProwlarrConnection } from "./ProwlarrConnection";
import { AgentInstructions } from "../agent-instructions";
import { adapterPage } from "./AdapterPage";
import { PROWLARR, throughProwlarr } from "../prowlarr";
import { Link, redirect } from "../router";
import { TableRow } from "../table-row";

/** Settings > Trackers: the Trackers, then the Adapters under their own headline. */
export function TrackersAndAdapters() {
  if (anyLoading(useTrackerList(), useAdapterList(), useConfigList("tracker"), useConfigList("adapter"), useFeeds(), useSettings())) {
    return (
      <section>
        <TrackersHead />
        <Loading />
      </section>
    );
  }
  return (
    <>
      <Trackers />
      <ProwlarrConnection />
      <Adapters />
    </>
  );
}

/** The old Adapters list address: opens the Trackers page at the Adapters headline. */
export function AdaptersAddress() {
  useEffect(() => redirect(ADAPTERS_LIST), []);
  return null;
}

export function Adapters() {
  const adapterList = useAdapterList();
  const trackerList = useTrackerList();
  const configured = useConfigList("adapter");
  const trackers = useConfigList("tracker");
  const [adding, setAdding] = useState(false);
  const absent = adapterList.status === "ready" ? adapterList.value.not_in_config : [];
  const head = (
    <ListHead
      title={
        <>
          Adapters <Help tip="adapters" about="Adapters" />
        </>
      }
      add={
        <span className="actions">
          <AgentInstructions />
          {absent.length > 0 && <ButtonPrimary onClick={() => setAdding(true)}>Add adapter</ButtonPrimary>}
        </span>
      }
    />
  );
  if (adapterList.status === "failed") return <ErrorBox error={adapterList.error} />;
  if (trackerList.status === "failed") return <ErrorBox error={trackerList.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (trackers.status === "failed") return <ErrorBox error={trackers.error} />;
  if (adapterList.status !== "ready" || trackerList.status !== "ready" || configured.status !== "ready" || trackers.status !== "ready") return <Loading />;
  const { adapters } = adapterList.value;
  const names = namesOf(trackerList.value, adapterList.value);
  const prowlarrs = new Set((trackers.value.kinds[0]?.items ?? []).filter((tracker) => throughProwlarr(tracker.item)).map((tracker) => tracker.id));
  // A file Config refused runs as no Adapter, so `adapter_list` lacks it; its row still offers Remove.
  const refused = (configured.value.kinds[0]?.items ?? []).filter((file) => !adapters.some((adapter) => adapter.id === file.id));
  // Used by and Saved are not drawn when empty for every row, nor Check while every one passes.
  const columns = { check: refused.length > 0 || adapters.some((adapter) => !adapter.check.passes), usedBy: adapters.some((adapter) => adapter.used_by.length > 0), saved: adapters.some((adapter) => adapterSavedWords(adapter, Date.now()) !== null) };
  // A width with no column still takes room: with none of the three, only Name and the bin are left.
  const widths = Object.values(columns).some(Boolean) ? ADAPTER_COLUMNS.widths : ADAPTER_COLUMNS.widths.slice(0, 2);
  return (
    <Anchored>
      {head}
      <ColumnTable columns={{ ...ADAPTER_COLUMNS, widths }} className="stack config-rows">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            {columns.usedBy && <Th tip="column.used_by">Used by</Th>}
            {columns.check && <th>Check</th>}
            {columns.saved && <th>Saved</th>}
            <th />
          </TableRow>
        </thead>
        <tbody>
          {adapters.map((adapter) => (
            <AdapterRow key={adapter.id} adapter={adapter} name={names.adapter(adapter.id)} prowlarrs={prowlarrs} columns={columns} />
          ))}
          {refused.map((file) => (
            <RefusedRow key={`file/${file.id}`} file={file} columns={columns} />
          ))}
        </tbody>
      </ColumnTable>
      {adding && absent.length > 0 && <AddAdapter choices={absent} onClose={() => setAdding(false)} />}
    </Anchored>
  );
}

/** The section scrolls into view when the address names it. */
function Anchored({ children }: { children: React.ReactNode }) {
  const section = useRef<HTMLElement>(null);
  useEffect(() => {
    if (location.hash === "#adapters") section.current?.scrollIntoView();
  }, []);
  return (
    <section id="adapters" ref={section}>
      {children}
    </section>
  );
}

/** One Bowerbird ships that is not here, saved as it ships. */
function AddAdapter({ choices, onClose }: { choices: ShippedAdapter[]; onClose: () => void }) {
  const [id, setId] = useState(choices[0]!.id);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<OperationError>();
  const add = async () => {
    setBusy(true);
    setFailed(undefined);
    try {
      const { shipped_item } = await call<AdapterContractOutput>("adapter_contract", { shipped: id });
      await saveSettings({ config: [{ kind: "adapter", id, item: shipped_item }] });
      onClose();
      return true;
    } catch (error) {
      setFailed(toOperationError(error));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog label="Add adapter" submit="Add adapter" busy={busy} actions={failed && <ErrorBox error={failed} />} onSubmit={add} onClose={onClose}>
      <div className="field" data-key="adapter">
        <FieldKey plain name="Adapter" htmlFor="add-adapter" />
        <div className="field-value">
          <select id="add-adapter" value={id} onChange={(event) => setId(event.target.value)}>
            {choices.map((choice) => (
              <option key={choice.id} value={choice.id}>
                {choice.name ?? choice.id}
              </option>
            ))}
          </select>
        </div>
      </div>
    </Dialog>
  );
}

const ADAPTER_COLUMNS = { name: "adapters", widths: ["200px", null, null], narrow: ["24%", "24%", "15%"] };

type Columns = { check: boolean; usedBy: boolean; saved: boolean };

/** `prowlarrs`: the Trackers whose Adapter reads Prowlarr in their own rows, so one word stands for them here. */
function AdapterRow({ adapter, name, prowlarrs, columns }: { adapter: ListedAdapter; name: string; prowlarrs: Set<string>; columns: Columns }) {
  const own = adapter.used_by.filter((id) => !prowlarrs.has(id));
  const removable = adapter.used_by.length === 0;
  const to = adapterPage(adapter.id);
  return (
    <TableRow rowStyle="plain" data-item={`adapter/${adapter.id}`} opens>
      <td className="row-name">
        <Link to={to}>
          <Named id={adapter.id} name={name} />
        </Link>
      </td>
      {columns.usedBy && (
        <td data-label="Used by">
          {adapter.used_by.length > 0 && (
            <span className="joined">
              <TrackerNames ids={own} link={trackerPage} />
              {own.length < adapter.used_by.length && `${own.length > 0 ? ", " : ""}${PROWLARR}`}
            </span>
          )}
        </td>
      )}
      {columns.check && <td data-label="Check"><span className={pillClass(adapter.check.passes ? undefined : "trouble")}>{adapterCheckWords(adapter.check)}</span></td>}
      {columns.saved && (
        <td className="muted" data-label="Saved">
          {adapterSavedWords(adapter, Date.now())}
        </td>
      )}
      <td className="row-actions">
        {/* Drawn disabled when it cannot act (rule 36). */}
        {removable ? <RemoveItem kind="adapter" id={adapter.id} name={name} /> : <BinButton what={`adapter ${name}`} onDelete={() => undefined} disabled />}
      </td>
    </TableRow>
  );
}

function RefusedRow({ file, columns }: { file: Item; columns: Columns }) {
  return (
    <TableRow rowStyle="plain" data-item={`file/${file.id}`}>
      <td className="row-name">{file.id}</td>
      {columns.usedBy && <td data-label="Used by" />}
      <td data-label="Check">
        <ItemTrouble file={file} />
      </td>
      {columns.saved && <td data-label="Saved" />}
      <td className="row-actions">
        <RemoveItem kind="adapter" id={file.id} />
      </td>
    </TableRow>
  );
}
