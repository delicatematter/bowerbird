// Settings > Trackers, under the Adapters headline: every Adapter, built in and added, in the same rows (#1820); a row opens its page (#1821).
import { ColumnTable, Th } from "../columns";
import { useEffect, useRef } from "react";
import { Help } from "../help";
import { BinButton } from "../bin";
import { ListHead } from "../page-head";
import { ErrorBox, ItemTrouble, Loading } from "../common";
import { Named, TrackerNames, namesOf, useAdapterList, useTrackerList } from "../tracker-names";
import type { Item, ListedAdapter } from "../types";
import { ADAPTER_ORIGIN_WORDS, BUILT_IN_CHANGED, adapterCheckWords, adapterSavedWords } from "../words";
import { RemoveItem } from "./SettingsBlocks";
import { ADAPTERS_LIST, Trackers, trackerPage, useConfigList } from "./Trackers";
import { AgentInstructions } from "../agent-instructions";
import { adapterPage } from "./AdapterPage";
import { Link, redirect } from "../router";
import { TableRow } from "../table-row";

/** Settings > Trackers: the Trackers, then the Adapters under their own headline. */
export function TrackersAndAdapters() {
  return (
    <>
      <Trackers />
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
  const head = (
    <ListHead
      title={
        <>
          Adapters <Help tip="adapters" about="Adapters" />
        </>
      }
      add={<AgentInstructions />}
    />
  );
  if (adapterList.status === "failed") return <ErrorBox error={adapterList.error} />;
  if (trackerList.status === "failed") return <ErrorBox error={trackerList.error} />;
  if (configured.status === "failed") return <ErrorBox error={configured.error} />;
  if (adapterList.status !== "ready" || trackerList.status !== "ready" || configured.status !== "ready") {
    return (
      <Anchored drawn={false}>
        {head}
        <Loading />
      </Anchored>
    );
  }
  const { adapters } = adapterList.value;
  const names = namesOf(trackerList.value, adapterList.value);
  // A file Config refused runs as no Adapter, so `adapter_list` lacks it; its row still offers Remove.
  const refused = (configured.value.kinds[0]?.items ?? []).filter(
    (file) => !adapters.some((adapter) => adapter.id === file.id && adapter.origin === "added"),
  );
  // A column empty for every row is not drawn.
  const columns = { usedBy: adapters.some((adapter) => adapter.used_by.length > 0), saved: adapters.some((adapter) => adapterSavedWords(adapter, Date.now()) !== null) };
  return (
    <Anchored drawn>
      {head}
      <ColumnTable columns={ADAPTER_COLUMNS} className="stack config-rows">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <Th tip="column.origin">Origin</Th>
            {columns.usedBy && <Th tip="column.used_by">Used by</Th>}
            <th>Check</th>
            {columns.saved && <th>Saved</th>}
            <th />
          </TableRow>
        </thead>
        <tbody>
          {adapters.map((adapter) => (
            <AdapterRow key={adapter.id} adapter={adapter} name={names.adapter(adapter.id)} columns={columns} />
          ))}
          {refused.map((file) => (
            <RefusedRow key={`file/${file.id}`} file={file} columns={columns} />
          ))}
        </tbody>
      </ColumnTable>
    </Anchored>
  );
}

/** The section scrolls into view once its rows are drawn when the address names it. */
function Anchored({ drawn, children }: { drawn: boolean; children: React.ReactNode }) {
  const section = useRef<HTMLElement>(null);
  useEffect(() => {
    if (drawn && location.hash === "#adapters") section.current?.scrollIntoView();
  }, [drawn]);
  return (
    <section id="adapters" ref={section}>
      {children}
    </section>
  );
}

const ADAPTER_COLUMNS = { name: "adapters", widths: ["140px", "280px"] };

type Columns = { usedBy: boolean; saved: boolean };

function AdapterRow({ adapter, name, columns }: { adapter: ListedAdapter; name: string; columns: Columns }) {
  const removable = adapter.origin === "added" && adapter.used_by.length === 0;
  const to = adapterPage(adapter.id);
  return (
    <TableRow rowStyle="plain" data-item={`adapter/${adapter.id}`}>
      <td className="row-name">
        <Link to={to}>
          <Named id={adapter.id} name={name} />
        </Link>
      </td>
      <td data-label="Origin">
        <span className="pill">{ADAPTER_ORIGIN_WORDS[adapter.origin]}</span>
        {adapter.built_in_changed && <> <span className="pill">{BUILT_IN_CHANGED}</span></>}
      </td>
      {columns.usedBy && (
        <td data-label="Used by">
          {adapter.used_by.length > 0 && (
            <span className="joined">
              <TrackerNames ids={adapter.used_by} link={trackerPage} />
            </span>
          )}
        </td>
      )}
      <td data-label="Check">
        <span className="pill">{adapterCheckWords(adapter.check)}</span>
      </td>
      {columns.saved && (
        <td className="muted" data-label="Saved">
          {adapterSavedWords(adapter, Date.now())}
        </td>
      )}
      <td className="row-actions">
        {/* Drawn disabled when it cannot act (rule 36). */}
        {removable ? <RemoveItem kind="adapter" id={adapter.id} name={name} /> : <BinButton what={`Adapter ${name}`} onDelete={() => undefined} disabled />}
      </td>
    </TableRow>
  );
}

function RefusedRow({ file, columns }: { file: Item; columns: Columns }) {
  return (
    <TableRow rowStyle="plain" data-item={`file/${file.id}`}>
      <td className="row-name">{file.id}</td>
      <td data-label="Origin" />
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
