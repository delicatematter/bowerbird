// Settings > Trackers: the Prowlarr whose indexers are Trackers here, one row under the list once it is connected.
import { useState } from "react";
import { BinButton } from "../bin";
import { CONNECTION_COLUMNS, ColumnTable } from "../columns";
import { ErrorBox, Loading, announceChange } from "../common";
import { ConnectionRow } from "../connection-row";
import { DraftProvider, SecretNamesUnder } from "../fields";
import { DraftDialog } from "../form";
import { Help, HintScope } from "../help";
import { ListHead } from "../page-head";
import { PROWLARR, PROWLARR_KEYS, PROWLARR_REMOVED, prowlarrUrl, throughProwlarr } from "../prowlarr";
import { askRow, reachedAsked, useReachTest } from "../reach";
import { saveSettings } from "../settings-save";
import { TableRow } from "../table-row";
import { useNames } from "../tracker-names";
import type { ProwlarrTestOutput } from "../types";
import { SettingRows, fieldAt, useSettings } from "./SettingsBlocks";
import { useConfigList } from "./Trackers";

/** Its address and key, as the add form and Edit ask for them. */
export function ProwlarrFields() {
  return (
    <HintScope value="">
      <SecretNamesUnder value="">
        <SettingRows page="trackers" only={PROWLARR_KEYS} needs={PROWLARR_KEYS} />
      </SecretNamesUnder>
    </HintScope>
  );
}

/** Takes the connection off, and with it its Trackers. */
export function ProwlarrBin({ onDeleted }: { onDeleted?: () => void }) {
  const saved = useConfigList("tracker");
  const names = useNames();
  const goes = saved.status === "ready" ? (saved.value.kinds[0]?.items ?? []).filter(({ item }) => throughProwlarr(item)).map(({ id }) => names.tracker(id)) : undefined;
  // Not all read yet, they go unnamed.
  const words = goes?.every(Boolean) ? goes.join(", ") : "its trackers";
  return (
    <BinButton
      what={`${PROWLARR} connection`}
      onDelete={async () => {
        await saveSettings(PROWLARR_REMOVED);
        onDeleted?.();
        announceChange();
      }}
      text={words && `Also deletes ${words}`}
    />
  );
}

export function ProwlarrConnection() {
  const settings = useSettings();
  if (settings.status === "failed") return <ErrorBox error={settings.error} />;
  if (settings.status === "loading") return <Loading />;
  const url = prowlarrUrl(settings.value.values);
  if (url === undefined) return null;
  const pinned = PROWLARR_KEYS.map((key) => fieldAt(settings.value.fields, key)?.pinned).find(Boolean) ?? undefined;
  return <Connection url={url} pinned={pinned} />;
}

function Connection({ url, pinned }: { url: string; pinned?: string }) {
  const { answer, testing, failed, test } = useReachTest<ProwlarrTestOutput>("prowlarr_test");
  const [editing, setEditing] = useState(false);
  return (
    <>
      <ListHead
        title={
          <>
            Prowlarr connection <Help tip="connections.prowlarr" about="Prowlarr connection" />
          </>
        }
      />
      <ColumnTable columns={CONNECTION_COLUMNS} className="stack config-rows">
        <thead>
          <TableRow rowStyle="head">
            <th>Name</th>
            <th>Address</th>
            <th />
          </TableRow>
        </thead>
        <tbody>
          <ConnectionRow
            id="prowlarr"
            name={PROWLARR}
            url={url}
            pinned={pinned}
            connect={{ connect: askRow(test, (answer) => answer.prowlarr), known: reachedAsked(answer?.prowlarr, failed, testing) }}
            onEdit={() => setEditing(true)}
            bin={<ProwlarrBin />}
          />
        </tbody>
      </ColumnTable>
      {editing && (
        <DraftProvider
          inHead
          onSaved={() => {
            setEditing(false);
            announceChange();
            void test();
          }}
        >
          <DraftDialog label={PROWLARR} submit="Save" onClose={() => setEditing(false)}>
            <ProwlarrFields />
          </DraftDialog>
        </DraftProvider>
      )}
    </>
  );
}
