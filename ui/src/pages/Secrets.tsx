// Settings > Advanced: the key's recipient, and every Secret with what names it.
import { Fragment, useState } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, useAction } from "../common";
import { useSecretList } from "../fields";
import { Link } from "../router";
import type { SecretUse } from "../types";
import { configItemWords } from "../words";
import { homeOf, kindHome, type SettingsPage } from "./SettingsBlocks";

/** What a Secret's use reads as, and the page that edits it. */
function whereUsed(use: SecretUse): { words: string; page?: SettingsPage } {
  if (use.by === "session") return { words: "Sessions", page: "account" };
  if (use.by === "settings" && use.field) return { words: use.field, page: homeOf(use.field) };
  if (use.id) return { words: configItemWords(use.by, use.id), page: kindHome(use.by) };
  return { words: use.by };
}

function UsedBy({ uses }: { uses: SecretUse[] }) {
  return uses.map((use, index) => {
    const { words, page } = whereUsed(use);
    return (
      <Fragment key={index}>
        {index > 0 && ", "}
        {page ? <Link to={`/settings/${page}`}>{words}</Link> : words}
      </Fragment>
    );
  });
}

export function Secrets() {
  const list = useSecretList();
  const action = useAction();
  const [copied, setCopied] = useState(false);
  const [confirming, setConfirming] = useState<string>();
  if (list.status === "loading") return <Loading />;
  if (list.status === "failed") return <ErrorBox error={list.error} />;
  const { recipient, secrets } = list.value;
  const copy = () => {
    void navigator.clipboard.writeText(recipient).then(() => setCopied(true));
  };
  const remove = (name: string) => action.run(() => call("secret_remove", { name }), () => setConfirming(undefined));
  return (
    <>
      <h2 className="section-title">Secrets</h2>
      <div className="panel">
        <dl className="fields">
          <dt>Recipient</dt>
          <dd className="recipient">
            <code>{recipient}</code>
            <button type="button" onClick={copy}>
              {copied ? "Copied" : "Copy"}
            </button>
          </dd>
        </dl>
        {action.error && <ErrorBox error={action.error} />}
        {secrets.length === 0 ? (
          <Empty title="No Secrets" />
        ) : (
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>Name</th>
                  <th>State</th>
                  <th>Used by</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {secrets.map((secret) => (
                  <tr key={secret.name}>
                    <td>
                      <code>{secret.name}</code>
                    </td>
                    <td>
                      <span className={`pill ${secret.set ? "pill-done" : "pill-off"}`}>{secret.set ? "Set" : "Unset"}</span>
                    </td>
                    <td>{secret.used_by.length === 0 ? <span className="muted">unused</span> : <UsedBy uses={secret.used_by} />}</td>
                    <td>
                      {secret.set &&
                        secret.used_by.length === 0 &&
                        (confirming === secret.name ? (
                          <span className="confirm">
                            <button type="button" className="danger" disabled={action.pending} onClick={() => remove(secret.name)}>
                              Delete
                            </button>
                            <button type="button" disabled={action.pending} onClick={() => setConfirming(undefined)}>
                              Back
                            </button>
                          </span>
                        ) : (
                          <button type="button" aria-label={`Delete ${secret.name}`} onClick={() => setConfirming(secret.name)}>
                            Delete…
                          </button>
                        ))}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </div>
    </>
  );
}
