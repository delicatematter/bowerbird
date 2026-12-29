// Settings > Advanced: every Secret with its last use.
import { call } from "../api";
import { BinButton } from "../bin";
import { Empty, ErrorBox, Loading, When } from "../common";
import { useSecretList } from "../fields";
import { Link } from "../router";
import { ListHead } from "../page-head";
import { TableRow } from "../table-row";
import type { SecretUse } from "../types";
import {
  capitalized,
  choiceWords,
  configItemWords,
  METADATA_SOURCE_LABEL,
  NOT_SET,
} from "../words";
import { CLIENT_NAMES } from "../download-client";
import { useItemName } from "./Automations";
import { kindHome } from "./SettingsBlocks";

/** A part of Bowerbird that reads a Secret, by `SecretUse.by`. */
const PART_WORDS: Record<string, string> = {
  ...METADATA_SOURCE_LABEL,
  ...CLIENT_NAMES,
  oidc: choiceWords("oidc"),
  lets_encrypt: "Let's Encrypt",
  webhook: "Webhooks",
  sonarr: "Sonarr",
  radarr: "Radarr",
};

/** What read a Secret: a Config item by its name, linked to its page; Sessions to Account. */
function By({ use }: { use: SecretUse }) {
  const itemName = useItemName();
  if (use.by === "session") return <Link to="/settings/account">Sessions</Link>;
  if (!use.id) return PART_WORDS[use.by] ?? use.by;
  const words = capitalized(configItemWords(use.by, use.id, itemName(use.by, use.id)) ?? "");
  const page = kindHome(use.by);
  return page ? <Link to={`/settings/${page}`}>{words}</Link> : words;
}

export function Secrets() {
  const list = useSecretList();
  if (list.status === "loading") return <Loading />;
  if (list.status === "failed") return <ErrorBox error={list.error} />;
  const { secrets } = list.value;
  return (
    <>
      <ListHead title="Secrets" />
      {secrets.length === 0 ? (
        <Empty title="No secrets" />
      ) : (
        <div className="table-scroll">
          <table className="stack">
            <thead>
              <TableRow rowStyle="head">
                <th>Name</th>
                <th>Last used</th>
                <th>By</th>
                <th />
              </TableRow>
            </thead>
            <tbody>
              {secrets.map((secret) => (
                <TableRow rowStyle="plain" key={secret.name}>
                  <td>
                    <code>{secret.name}</code>
                  </td>
                  <td data-label="Last used">{!secret.set ? NOT_SET : secret.last_use && <When at={secret.last_use.at} />}</td>
                  <td data-label="By">{secret.last_use && <By use={secret.last_use} />}</td>
                  <td>
                    {secret.set && secret.used_by.length === 0 && (
                      <BinButton what={`secret ${secret.name}`} onDelete={() => call("secret_remove", { name: secret.name })} />
                    )}
                  </td>
                </TableRow>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
