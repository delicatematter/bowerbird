// The fields of Send webhook: where it goes, its headers and the key it is signed with; and what a test would send.
import { useState, type ReactNode } from "react";
import type { ChangedParts, HeaderRow } from "../automations";
import { ACTIONS, headerRefusal, SIGNATURE_HEADER } from "../automations";
import { BinButton } from "../bin";
import { ButtonLink, ButtonSecondary } from "../button";
import { FieldError } from "../fields";
import { useRefusal } from "../form-hold";
import { Help } from "../help";
import { Modal } from "../modal";
import { SettingsGroup } from "../page-head";
import { SECRET_MASK, SecretBox } from "../secret-box";
import type { SaveFieldError, WebhookRequest } from "../types";
import { WebhookKey } from "../webhook-key";
import { REQUIRED } from "../words";
import { Row } from "./automation-row";

type Refused = Pick<SaveFieldError, "message">;
type ErrorsAt = (field: string) => Refused[];

type Props = { url: string; /** Whether it must have a URL. */ needed: boolean; rows: HeaderRow[]; changed: ChangedParts; errorsAt: ErrorsAt; onUrl: (url: string) => void; onRows: (rows: HeaderRow[]) => void };

/** Beside the action that sends it; `inAction` left out, in a panel of its own under code. */
export function WebhookFields(props: Props & { inAction?: boolean }) {
  const { url, needed, rows, changed, errorsAt, onUrl, onRows, inAction } = props;
  const [refused, leave] = useRefusal(needed && url.trim() === "" ? REQUIRED : undefined, url);
  const inRows = rows.flatMap(({ name }) => errorsAt(`webhook.headers.${name}`));
  const urlErrors = refused ? [{ message: refused }] : errorsAt("webhook.url");
  const add = <ButtonSecondary onClick={() => onRows([...rows, { name: "", typed: "" }])}>Add header</ButtonSecondary>;
  const address = (
    <Row word="URL" tip="automation.url" required={needed} inAction={inAction} changed={changed.url} errors={urlErrors}>
      <input type="text" className="text-long" aria-label="URL" value={url} aria-invalid={urlErrors.length > 0 || undefined} onBlur={leave} onChange={(event) => onUrl(event.target.value)} />
    </Row>
  );
  const headers = (
    <Row word="Headers" tip="automation.headers" wide inAction={inAction} changed={changed.headers} errors={errorsAt("webhook.headers").filter((error) => !inRows.includes(error))}>
      <div className="header-rows">
        <code>{SIGNATURE_HEADER}</code>
        <span className="header-value header-signature tone-info">
          <span>
            Signature <Help tip="webhook.signature" about={SIGNATURE_HEADER} />
          </span>
          {rows.length === 0 && add}
        </span>
        {rows.map((_, at) => (
          <Header key={at} rows={rows} at={at} errors={errorsAt(`webhook.headers.${rows[at].name}`)} add={at === rows.length - 1 && add} onChange={(next) => onRows(rows.map((one, index) => (index === at ? next : one)))} onRemove={() => onRows(rows.filter((_, index) => index !== at))} />
        ))}
      </div>
    </Row>
  );
  const key = (
    <Row word="Public key" tip="webhook.key" inAction={inAction} changed={false}>
      <WebhookKey />
    </Row>
  );
  return inAction ? (
    <>
      {address}
      {headers}
      {key}
    </>
  ) : (
    <SettingsGroup title="Webhook">
      {address}
      {key}
      {headers}
    </SettingsGroup>
  );
}

/** `add`: the button after the last one. */
function Header({ rows, at, errors, add, onChange, onRemove }: { rows: HeaderRow[]; at: number; errors: Refused[]; add: ReactNode; onChange: (row: HeaderRow) => void; onRemove: () => void }) {
  const row = rows[at];
  const { name, secret, typed } = row;
  const [badName, leaveName] = useRefusal(headerRefusal(rows, at), name);
  const [noValue, leaveValue] = useRefusal(secret === undefined && typed === "" ? REQUIRED : undefined, typed);
  return (
    <>
      {/* A stored value stays with its name. */}
      {secret === undefined ? (
        <input type="text" className="type-entry" aria-label="Header name" placeholder="Name" value={name} aria-invalid={!!badName || undefined} onBlur={leaveName} onChange={(event) => onChange({ ...row, name: event.target.value.trim() })} />
      ) : (
        <code>{name}</code>
      )}
      <div className="header-value" onBlur={leaveValue}>
        <SecretBox label={`Value of ${name || "the header"}`} stored={secret !== undefined} typed={typed} refused={!!noValue} onType={(typed) => onChange({ ...row, typed })} />
      </div>
      <span className="header-bin">
        <BinButton remove word="Remove" what={name ? `header ${name}` : "header"} onDelete={onRemove} />
      </span>
      {add && <span className="header-add">{add}</span>}
      {badName && <FieldError>{badName}</FieldError>}
      {noValue && (
        <div className="header-value">
          <FieldError>{noValue}</FieldError>
        </div>
      )}
      {errors.map((error, index) => (
        <FieldError key={index}>{error.message}</FieldError>
      ))}
    </>
  );
}

/** What a test's event would send, opened from its row. */
export function WebhookSent({ request, url, rows }: { request: WebhookRequest; url: string; rows: HeaderRow[] }) {
  const [open, setOpen] = useState(false);
  const { at, trigger, automation, title, season, release } = request.body;
  const own = new Set(rows.map(({ name }) => name.toLowerCase()));
  const headers = [[SIGNATURE_HEADER, SECRET_MASK], ...rows.map(({ name }) => [name, SECRET_MASK]), ...Object.entries(request.headers).filter(([name]) => !own.has(name))];
  return (
    <>
      <span>
        <ButtonLink onClick={() => setOpen(true)}>{ACTIONS.webhook_send}</ButtonLink>
      </span>
      {open && (
        <Modal label="Webhook" className="why-tags" onClose={() => setOpen(false)}>
          <div className="dialog-head">
            <h2>Webhook</h2>
          </div>
          <div className="dialog-scroll">
            <pre className="type-code">{[`POST ${url}`, ...headers.map(([name, value]) => `${name}: ${value}`), "", JSON.stringify({ id: "webhook_…", at, trigger, automation, title, season, release }, null, 2)].join("\n")}</pre>
          </div>
          <div className="actions">
            <ButtonSecondary onClick={() => setOpen(false)}>Close</ButtonSecondary>
          </div>
        </Modal>
      )}
    </>
  );
}
