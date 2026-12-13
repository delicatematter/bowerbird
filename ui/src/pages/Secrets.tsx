// Settings > Advanced: the key's recipient, and every Secret with what names it.
import { useState } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, useAction } from "../common";
import { useSecretList } from "../fields";
import type { SecretUse } from "../types";

const whereUsed = (use: SecretUse) => [use.by, use.id, use.field].filter((part) => part != null).join(" ");

export function Secrets() {
  const list = useSecretList();
  const action = useAction();
  const [copied, setCopied] = useState(false);
  if (list.status === "loading") return <Loading />;
  if (list.status === "failed") return <ErrorBox error={list.error} />;
  const { recipient, secrets } = list.value;
  const copy = () => {
    void navigator.clipboard.writeText(recipient).then(() => setCopied(true));
  };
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
                    <td>{secret.used_by.length === 0 ? <span className="muted">unused</span> : secret.used_by.map(whereUsed).join(", ")}</td>
                    <td>
                      {secret.set && (
                        <button
                          type="button"
                          className="danger"
                          aria-label={`Delete ${secret.name}`}
                          disabled={action.pending || secret.used_by.length > 0}
                          onClick={() => action.run(() => call("secret_remove", { name: secret.name }))}
                        >
                          Delete
                        </button>
                      )}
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
