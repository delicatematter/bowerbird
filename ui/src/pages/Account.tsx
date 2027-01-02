import { useState, type ReactNode } from "react";
import { call, sessionValue, type OperationError } from "../api";
import type { AnyText } from "../free-text";
import { ListHead, PageHead } from "../page-head";
import { anyLoading, Empty, ErrorBox, Loading, When, useAction, useCopy, useLoad } from "../common";
import { BinButton } from "../bin";
import { session, signIn } from "../auth";
import { FieldError, FieldKey, CopyText, PlainRow, RequiredMark, UnitInput, useDraft } from "../fields";
import { ButtonCopy, ButtonPrimary } from "../button";
import { Dialog } from "../form";
import { Modal } from "../modal";
import { useRefusal } from "../form-hold";
import { followSession, useNow, type LiveMessage } from "../live";
import type { Token, TokenAddOutput, TokenListOutput, TokenScope, TokenSetOutput, User, UserListOutput } from "../types";
import { spanUnit } from "../units";
import { displayNameProblem, emailProblem, lifetimeProblem, passwordMismatch, passwordProblem, REQUIRED } from "../words";
import { Help, tipText } from "../help";
import { NEW_TOKEN_SCOPES, ScopeNeeded, ScopeTicks } from "../scope-ticks";
import { TOKEN_LIFETIME, useSettings } from "../settings";
import { at } from "../tree";
import { SecretBox } from "../secret-box";
import { SignOut } from "../sign-out";
import { TableRow } from "../table-row";
import { SettingValues, SignInMethods } from "./SettingsBlocks";

/** When a Token with `metrics` alone ends unless it was given a lifetime. */
const NEVER = "Never";

const ADD_TOKEN = "Add token";

const AGENTS_GUIDE = "https://github.com/DelicateMatter/bowerbird#agents";

/** Your Username and password, how people sign in and who can, and the Tokens agents and scrapers hold. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  const methods = useLoad("session:methods", session, false);
  const waits = anyLoading(methods, useSettings(), useUsers(), useTokens());
  return (
    <section>
      <PageHead title="Sign-in and tokens" summary={user.email} />
      {waits && <Loading />}
      {!waits && methods.status === "failed" && <ErrorBox error={methods.error} />}
      {!waits && methods.status === "ready" && (
        <SignInMethods
          signIn={methods.value}
          account={<Username user={user} onChanged={onChanged} />}
          signOut={
            <span className="account-sign-out">
              <SignOut onDone={onChanged} />
            </span>
          }
          lists={
            <>
              <Users user={user} />
              <Tokens />
            </>
          }
          password={(on) => on && <Password user={user} onChanged={onChanged} />}
        />
      )}
    </section>
  );
}

const USERNAME = "username";
const PASSWORD = "password";
const CURRENT_PASSWORD = "current-password";

/**
 * A row the page's Save sends by `user_set`, as it sends a setting; `data-own`, not `data-key`: it is no setting.
 * `name` is a plain word: it is no key. `refused`: what the server said of the last save.
 */
function OwnRow(props: {
  id: string;
  name: string;
  tip?: string;
  typed: string;
  changed: boolean;
  required?: boolean;
  refusal?: string;
  refused?: AnyText;
  children: ReactNode;
}) {
  const { required = false } = props;
  const [shown, leave] = useRefusal(required && props.typed === "" ? REQUIRED : props.refusal, props.typed);
  const refusal = shown ?? props.refused;
  return (
    <div className={`field${props.changed ? " changed" : ""}${refusal ? " invalid" : ""}`} data-own={props.id} onBlur={leave}>
      <FieldKey plain name={props.name} htmlFor={props.id}>
        <RequiredMark when={required} />
        <Help tip={props.tip} about={props.name} />
        {props.changed && <span className="visually-hidden"> changed</span>}
      </FieldKey>
      <div className="field-value">
        {props.children}
        {refusal && <FieldError>{refusal}</FieldError>}
      </div>
    </div>
  );
}

const usernameProblem = (name: string) => (name.trim() === "" ? REQUIRED : displayNameProblem(name));

function Username({ user, onChanged }: { user: User; onChanged: () => void }) {
  const draft = useDraft();
  const saved = user.display_name ?? "";
  const edit = draft.own[USERNAME];
  const name = edit?.value ?? saved;
  const problem = usernameProblem(name);
  const type = (text: string) =>
    draft.setOwn(
      USERNAME,
      text === saved
        ? undefined
        : {
            value: text,
            save: async () => {
              const refused = usernameProblem(text);
              if (refused) throw new Error(refused);
              await call<User>("user_set", { display_name: text });
              onChanged();
            },
          },
    );
  return (
    <OwnRow id={USERNAME} name="Username" typed={name} changed={edit !== undefined} refusal={edit && problem} refused={draft.ownErrors[USERNAME]}>
      <input id={USERNAME} type="text" autoComplete="username" value={name} onChange={(e) => type(e.target.value)} />
    </OwnRow>
  );
}

/**
 * The shared Secret field: a typed password replaces the stored one at Save. It ends every Session of the user, this one
 * too, so the save signs in again with it. Whoever has a password gives it too; what the server refuses is about that one.
 */
function Password({ user, onChanged }: { user: User; onChanged: () => void }) {
  const draft = useDraft();
  const [typed = "", current = ""] = JSON.parse(draft.own[PASSWORD]?.value ?? "[]") as string[];
  const refused = draft.ownErrors[PASSWORD];
  const type = (text: string, was: string) =>
    draft.setOwn(
      PASSWORD,
      text === "" && was === ""
        ? undefined
        : {
            value: JSON.stringify([text, was]),
            save: async () => {
              await call<User>("user_set", { password: text, current_password: user.password ? was : undefined });
              // Someone the proxy signed in holds no Session to renew.
              if (sessionValue()) await signIn(user.email, text);
              followSession();
              onChanged();
            },
          },
    );
  return (
    <>
      <OwnRow
        id={PASSWORD}
        name="Password"
        tip="account.password"
        typed={typed}
        changed={typed !== ""}
        refusal={typed === "" && current !== "" ? REQUIRED : passwordProblem(typed)}
        refused={user.password ? undefined : refused}
      >
        <span className="secret">
          <SecretBox label="Password" stored={user.password} typed={typed} onType={(text) => type(text, current)} />
        </span>
      </OwnRow>
      {user.password && (
        <OwnRow
          id={CURRENT_PASSWORD}
          name="Current password"
          typed={current}
          changed={current !== ""}
          required={typed !== ""}
          refused={refused}
        >
          <span className="secret">
            <SecretBox label="Current password" stored={false} typed={current} onType={(text) => type(typed, text)} />
          </span>
        </OwnRow>
      )}
    </>
  );
}

/** One labeled row of a dialog, its refusal beside the input. */
function Row(props: { id: string; label: string; typed: string; required?: boolean; refusal?: AnyText; children: ReactNode }) {
  const { id, label, required = false, children } = props;
  const [refusal, leave] = useRefusal(props.typed === "" && required ? REQUIRED : props.refusal, props.typed);
  return (
    <div className={refusal ? "field invalid" : "field"} onBlur={leave}>
      <label className="field-key" htmlFor={id}>
        {label}
        <RequiredMark when={required} />
      </label>
      <div className="field-value">
        {children}
        {refusal && <FieldError>{refusal}</FieldError>}
      </div>
    </div>
  );
}

/** A new password typed twice; Save waits until it is long enough and the two agree. */
function NewPassword(props: {
  id: string;
  label: string;
  value: string;
  again: string;
  required: boolean;
  autoFocus?: boolean;
  onChange: (value: string) => void;
  onAgain: (again: string) => void;
}) {
  const { id, label, value, again, required, autoFocus, onChange, onAgain } = props;
  return (
    <>
      <Row id={id} label={label} typed={value} required={required} refusal={passwordProblem(value)}>
        <input
          id={id}
          type="password"
          autoFocus={autoFocus}
          required={required}
          autoComplete="new-password"
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      </Row>
      <Row id={`${id}-again`} label={`Confirm ${label.toLowerCase()}`} typed={again} required={required || value !== ""} refusal={passwordMismatch(value, again)}>
        <input
          id={`${id}-again`}
          type="password"
          required={required || value !== ""}
          autoComplete="new-password"
          value={again}
          onChange={(e) => onAgain(e.target.value)}
        />
      </Row>
    </>
  );
}

const userChanged = (change: LiveMessage) =>
  change.kind === "event" && ["user.added", "user.changed"].includes(change.event.name);

const useUsers = () => useLoad("user_list", () => call<UserListOutput>("user_list", {}), userChanged);

function Users({ user }: { user: User }) {
  const methods = useLoad("session:methods", session, false);
  const people = useUsers();
  const remove = useAction();
  const [adding, setAdding] = useState(false);
  return (
    <>
      <ListHead
        title={
          <>
            Users <Help tip="users" about="Users" />
          </>
        }
        add={<ButtonPrimary onClick={() => setAdding(true)}>Add user</ButtonPrimary>} />
      {remove.error && <ErrorBox error={remove.error} />}
      {people.status === "failed" && <ErrorBox error={people.error} />}
      {people.status === "ready" && (
        <table className="stack account-list">
          <thead>
            <TableRow rowStyle="head">
              <th>Email</th>
              <th>Name</th>
              <th>Added</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {people.value.users.map((person) => (
              <TableRow rowStyle="plain" key={person.id}>
                <td className="row-name">{person.email}</td>
                <td data-label="Name">
                  {person.display_name && (
                    <span className="user-name" title={person.display_name}>
                      {person.display_name}
                    </span>
                  )}
                </td>
                <td className="muted" data-label="Added">
                  <When at={person.added_at} />
                </td>
                <td className="row-actions">
                  {person.id !== user.id && (
                    <BinButton what={`user ${person.email}`} text="Also revokes their tokens" onDelete={() => call<User>("user_remove", { email: person.email })} />
                  )}
                </td>
              </TableRow>
            ))}
          </tbody>
        </table>
      )}
      {adding && methods.status === "ready" && (
        <AddUserDialog passwordNeeded={!methods.value.oidc && !methods.value.proxy} passwords={methods.value.password_sign_in} onClose={() => setAdding(false)} />
      )}
    </>
  );
}

function AddUserDialog({ passwordNeeded, passwords, onClose }: { passwordNeeded: boolean; passwords: boolean; onClose: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const { pending, error, run, clear } = useAction();
  // The email of a user already here: said at the field until it is edited.
  const taken = error?.kind === "conflict" ? error.message : undefined;
  return (
    <Dialog
      label="Add user"
      submit="Add user"
      dirty={email !== "" || password !== "" || again !== ""}
      busy={pending}
      actions={error && !taken && <ErrorBox error={error} />}
      onSubmit={() => run(() => call<User>("user_add", password === "" ? { email } : { email, password }), onClose)}
      onClose={onClose}
    >
      <Row id="user-email" label="Email" typed={email} required refusal={emailProblem(email) ?? taken}>
        <input
          id="user-email"
          type="email"
          autoFocus
          required
          autoComplete="off"
          value={email}
          onChange={(e) => {
            setEmail(e.target.value);
            clear();
          }}
        />
      </Row>
      {passwords && (
        <NewPassword
          id="user-password"
          label="Password"
          value={password}
          again={again}
          required={passwordNeeded}
          onChange={setPassword}
          onAgain={setAgain}
        />
      )}
    </Dialog>
  );
}

const tokenChanged = (change: LiveMessage) =>
  change.kind === "event" && ["token.added", "token.changed", "token.removed"].includes(change.event.name);

/** Every valid Token and the MCP address. */
const useTokens = () => useLoad("token_list", () => call<TokenListOutput>("token_list", {}), tokenChanged);

function Tokens() {
  const loaded = useTokens();
  const now = useNow();
  const tokens = loaded.status === "ready" ? loaded.value.tokens.filter((token) => !token.expires_at || Date.parse(token.expires_at) > now) : [];
  const action = useAction();
  const [adding, setAdding] = useState(false);
  const [made, setMade] = useState<TokenAddOutput>();
  const [editing, setEditing] = useState<Token>();

  return (
    <>
      <SettingValues
        page="account"
        only={[TOKEN_LIFETIME]}
        add={<ButtonPrimary onClick={() => setAdding(true)}>{ADD_TOKEN}</ButtonPrimary>}
        title={
          <>
            Tokens <Help tip="tokens" about="Tokens" />
          </>
        }
        after={
          loaded.status === "ready" && (
            <>
              <PlainRow name="MCP">
                <McpAddress address={loaded.value.mcp_url} />
              </PlainRow>
              <PlainRow name="Guide">
                <a href={AGENTS_GUIDE} target="_blank" rel="noreferrer">
                  Connect an agent
                </a>
              </PlainRow>
            </>
          )
        }
      />
      {action.error && <ErrorBox error={action.error} />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (tokens.length === 0 ? (
          <Empty title="No tokens" />
        ) : (
          <table className="stack account-list">
            <thead>
              <TableRow rowStyle="head">
                <th className="token-names">Name</th>
                <th>Scopes</th>
                <th>User</th>
                <th>Added</th>
                <th>Ends</th>
                <th />
              </TableRow>
            </thead>
            <tbody>
              {tokens.map((token) => (
                <TableRow rowStyle="plain" key={token.id} opens={() => setEditing(token)}>
                  <td>
                    <span className="token-name">{token.name}</span>
                  </td>
                  <td data-label="Scopes">
                    <code>{token.scopes.join(", ")}</code>
                  </td>
                  <td data-label="User">{token.user}</td>
                  <td className="muted" data-label="Added">
                    <When at={token.added_at} />
                  </td>
                  <td className="muted" data-label="Ends">
                    {token.expires_at ? <When at={token.expires_at} /> : NEVER}
                  </td>
                  <td className="row-actions">
                    <button type="button" aria-label={`Edit token ${token.name}`} onClick={() => setEditing(token)}>
                      Edit
                    </button>
                    <BinButton word="Revoke" what={`token ${token.name}`} onDelete={() => call<Token>("token_remove", { token_id: token.id })} />
                  </td>
                </TableRow>
              ))}
            </tbody>
          </table>
        ))}
      {adding && <AddTokenDialog onAdded={setMade} onClose={() => setAdding(false)} />}
      {editing && <EditTokenDialog token={editing} onClose={() => setEditing(undefined)} />}
      {made && <NewTokenDialog made={made} onClose={() => setMade(undefined)} />}
    </>
  );
}

function AddTokenDialog({ onAdded, onClose }: { onAdded: (made: TokenAddOutput) => void; onClose: () => void }) {
  const [name, setName] = useState("");
  const [scopes, setScopes] = useState(NEW_TOKEN_SCOPES);
  const [lifetime, setLifetime] = useState<string>();
  const { pending, error, run } = useAction();
  const settings = useSettings();
  const lasts = settings.status === "ready" ? at(settings.value.values, TOKEN_LIFETIME) : undefined;
  const ends = sameScopes(scopes, ["metrics"]) ? NEVER : typeof lasts === "string" ? lasts : undefined;
  const add = () => call<TokenAddOutput>("token_add", { name, scopes, lifetime }).then(onAdded);
  return (
    <Dialog
      label={ADD_TOKEN}
      submit={ADD_TOKEN}
      dirty={name !== "" || lifetime !== undefined || !sameScopes(scopes, NEW_TOKEN_SCOPES)}
      busy={pending}
      ready={scopes.length > 0}
      actions={<TokenRefusal scopes={scopes} error={error} />}
      onSubmit={() => run(add, onClose)}
      onClose={onClose}
    >
      <Row id="token-name" label="Name" typed={name} required refusal={usernameProblem(name)}>
        <input id="token-name" autoFocus required autoComplete="off" value={name} onChange={(e) => setName(e.target.value)} />
      </Row>
      <ScopeTicks scopes={scopes} onChange={setScopes} />
      <Row id="token-lifetime" label="Ends after" typed={lifetime ?? ""} refusal={lifetimeProblem(lifetime)}>
        {/* A new key: the unit is read from the placeholder once. */}
        <UnitInput key={ends} id="token-lifetime" label="Ends after" unit={spanUnit("d")} stored={lifetime} placeholder={ends} placeholderAlone={ends === NEVER} onChange={setLifetime} />
      </Row>
    </Dialog>
  );
}

/** Under the button: what refused the last press, then what holds it, so a tick never moves the box. */
const TokenRefusal = ({ scopes, error }: { scopes: TokenScope[]; error?: OperationError }) => (
  <>
    {error && <ErrorBox error={error} />}
    <ScopeNeeded scopes={scopes} />
  </>
);

const sameScopes = (one: TokenScope[], other: TokenScope[]) => one.join() === other.join();

/** What it may do from its next call on. */
function EditTokenDialog({ token, onClose }: { token: Token; onClose: () => void }) {
  const [scopes, setScopes] = useState(token.scopes);
  const { pending, error, run } = useAction();
  const changed = !sameScopes(scopes, token.scopes);
  return (
    <Dialog
      label={`Edit token ${token.name}`}
      submit="Save"
      dirty={changed}
      busy={pending}
      ready={changed && scopes.length > 0}
      actions={<TokenRefusal scopes={scopes} error={error} />}
      onSubmit={() => run(() => call<TokenSetOutput>("token_set", { token_id: token.id, scopes, was: token.scopes }), onClose)}
      onClose={onClose}
    >
      <ScopeTicks
        scopes={scopes}
        saved={token.scopes}
        locked={
          !token.expires_at && (
            <>
              A token that never ends takes only <code>metrics</code>
            </>
          )
        }
        onChange={setScopes}
      />
    </Dialog>
  );
}

/** The one time an added Token's value is shown. Selected, as Copy needs https. */
function NewTokenDialog({ made, onClose }: { made: TokenAddOutput; onClose: () => void }) {
  const [copied, copy] = useCopy();
  return (
    <Modal label={`Token ${made.token.name}`} className="instructions-dialog token-dialog" onClose={onClose}>
      <div className="dialog-head">
        <h2>Token {made.token.name}</h2>
      </div>
      <p>Shown once, copy it now</p>
      <textarea aria-label="Token" readOnly autoFocus spellCheck={false} value={made.value} onFocus={(e) => e.target.select()} />
      <div className="actions">
        <ButtonCopy copied={copied} onClick={() => copy(() => made.value)} />
        <button type="button" onClick={onClose}>
          Close
        </button>
      </div>
    </Modal>
  );
}

/** The MCP address: the DNS name and `/mcp`, read-only with Copy, as the Redirect URL is; without the DNS name, where to set it. */
function McpAddress({ address }: { address: string | null }) {
  return address ? <CopyText name="MCP" text={address} /> : <span className="muted">{tipText("auth.oidc_needs_name")}</span>;
}
