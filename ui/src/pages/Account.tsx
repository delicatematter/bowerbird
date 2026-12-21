import { useState, type ReactNode } from "react";
import { call } from "../api";
import { ListHead, PageHead } from "../page-head";
import { Empty, ErrorBox, Loading, When, useAction, useLoad } from "../common";
import { BinButton } from "../bin";
import { Confirm, useConfirm } from "../confirm";
import { session, signIn } from "../auth";
import { FieldError, FieldKey, PinnedText, RequiredMark, useDraft, useShown } from "../fields";
import { ButtonPrimary } from "../button";
import { Dialog } from "../form";
import { followSession, type LiveMessage } from "../live";
import type { SessionState, Token, TokenListOutput, User, UserListOutput } from "../types";
import { displayNameProblem, emailProblem, passwordMismatch, passwordProblem, REQUIRED } from "../words";
import { Help } from "../help";
import { SecretBox } from "../secret-box";
import { SettingValues, SignInMethods } from "./SettingsBlocks";

const TOKEN_LIFETIME = "auth.token_lifetime";

/** Your Username and password, how people sign in and who can, and the Tokens agents got through MCP login. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  const methods = useLoad("session:methods", session, false);
  return (
    <section>
      <PageHead title="Sign-in and Tokens" summary={user.email} />
      {methods.status === "loading" && <Loading />}
      {methods.status === "failed" && <ErrorBox error={methods.error} />}
      {methods.status === "ready" && (
        <SignInMethods signIn={methods.value} account={<Username user={user} onChanged={onChanged} />} password={(on) => on && <Password user={user} onChanged={onChanged} />} />
      )}
      <Users user={user} />
      <Tokens />
    </section>
  );
}

const USERNAME = "username";
const PASSWORD = "password";

/**
 * A row the page's Save sends by `user_set`, as it sends a setting (#2944); `data-own`, not `data-key`: it is no setting.
 * `name` is key-shaped so the group reads as one form with its keys.
 */
function OwnRow(props: { id: string; name: string; changed: boolean; refusal?: string; children: ReactNode }) {
  const draft = useDraft();
  const [shown, leave] = useShown(draft.tried);
  const refusal = (shown ? props.refusal : undefined) ?? draft.ownErrors[props.id];
  return (
    <div className={`field${props.changed ? " changed" : ""}${refusal ? " invalid" : ""}`} data-own={props.id} onBlur={leave}>
      <FieldKey name={props.name} htmlFor={props.id}>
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
    <OwnRow id={USERNAME} name="account.username" changed={edit !== undefined} refusal={problem}>
      <input id={USERNAME} type="text" className="text-short" autoComplete="username" value={name} onChange={(e) => type(e.target.value)} />
    </OwnRow>
  );
}

/**
 * The shared Secret field: a typed password replaces the stored one at Save. It ends every Session of the user, this one
 * too, so the save signs in again with it.
 */
function Password({ user, onChanged }: { user: User; onChanged: () => void }) {
  const draft = useDraft();
  const typed = draft.own[PASSWORD]?.value ?? "";
  const problem = passwordProblem(typed);
  const type = (text: string) =>
    draft.setOwn(
      PASSWORD,
      text === ""
        ? undefined
        : {
            value: text,
            save: async () => {
              const refused = passwordProblem(text);
              if (refused) throw new Error(refused);
              await call<User>("user_set", { password: text });
              await signIn(user.email, text);
              followSession();
              onChanged();
            },
          },
    );
  return (
    <OwnRow id={PASSWORD} name="account.password" changed={typed !== ""} refusal={problem}>
      <span className="secret">
        <SecretBox label="Password" stored={user.password} typed={typed} onType={type} />
      </span>
    </OwnRow>
  );
}

/** One labeled row of a dialog, its refusal beside the input. */
function Row(props: { id: string; label: string; required?: boolean; refusal?: string; children: ReactNode }) {
  const { id, label, required = false, children } = props;
  const [shown, leave] = useShown();
  const refusal = shown ? props.refusal : undefined;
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
      <Row id={id} label={label} required={required} refusal={passwordProblem(value)}>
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
      <Row id={`${id}-again`} label={`Confirm ${label.toLowerCase()}`} required={required} refusal={passwordMismatch(value, again)}>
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
  change.kind === "event" && ["user_added", "user_changed"].includes(change.event.name);

function Users({ user }: { user: User }) {
  const methods = useLoad("session:methods", session, false);
  const people = useLoad("user_list", () => call<UserListOutput>("user_list", {}), userChanged);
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
        add={<ButtonPrimary label="Add User" onClick={() => setAdding(true)}>Add</ButtonPrimary>} />
      {methods.status === "ready" && (
        <dl className="fields">
          <dt>Methods</dt>
          <dd>{methodWords(methods.value)}</dd>
        </dl>
      )}
      {remove.error && <ErrorBox error={remove.error} />}
      {people.status === "loading" && <Loading />}
      {people.status === "failed" && <ErrorBox error={people.error} />}
      {people.status === "ready" && (
        <table className="stack account-list">
          <thead>
            <tr>
              <th>Email</th>
              <th>Name</th>
              <th>Added</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {people.value.users.map((person) => (
              <tr key={person.id}>
                <td className="row-name">{person.email}</td>
                <td data-label="Name">
                  {person.display_name ? (
                    <span className="user-name" title={person.display_name}>
                      {person.display_name}
                    </span>
                  ) : (
                    <span className="muted">–</span>
                  )}
                </td>
                <td className="muted" data-label="Added">
                  <When at={person.added_at} />
                </td>
                <td className="row-actions">
                  {person.id !== user.id && (
                    <AskFirst
                      label="Remove"
                      busyLabel="Removing…"
                      about={person.email}
                      busy={remove.pending}
                      onConfirm={() => remove.run(() => call<User>("user_remove", { email: person.email }))}
                    />
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {adding && methods.status === "ready" && (
        <AddUserDialog passwordNeeded={!methods.value.oidc} passwords={methods.value.password_sign_in} onClose={() => setAdding(false)} />
      )}
    </>
  );
}

function methodWords({ oidc, password_sign_in }: SessionState): string {
  return [password_sign_in && "password", oidc].filter(Boolean).join(", ");
}

function AddUserDialog({ passwordNeeded, passwords, onClose }: { passwordNeeded: boolean; passwords: boolean; onClose: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const { pending, error, run } = useAction();
  const badEmail = emailProblem(email);
  return (
    <Dialog
      label="Add User"
      submit="Add"
      dirty={email !== "" || password !== "" || again !== ""}
      ready={!badEmail && (!passwordNeeded || password !== "") && !passwordProblem(password) && again === password}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={() => run(() => call<User>("user_add", password === "" ? { email } : { email, password }), onClose).then((worked) => worked && { name: email })}
      onClose={onClose}
    >
      <Row id="user-email" label="Email" required refusal={email !== "" ? badEmail : undefined}>
        <input
          id="user-email"
          type="email"
          autoFocus
          required
          autoComplete="off"
          value={email}
          onChange={(e) => setEmail(e.target.value)}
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
  change.kind === "event" && ["token_added", "token_revoked"].includes(change.event.name);

/** Every valid Token and the MCP address. */
export const useTokens = () => useLoad("token_list", () => call<TokenListOutput>("token_list", {}), tokenChanged);

function Tokens() {
  const loaded = useTokens();
  const action = useAction();
  // `token_list` lists valid Tokens only, so the revoked one is named here.
  const [revoked, setRevoked] = useState<Token>();
  const revoke = (token: Token) => action.run(() => call<Token>("token_remove", { token_id: token.id }), setRevoked);

  return (
    <>
      <SettingValues
        page="account"
        only={[TOKEN_LIFETIME]}
        title={
          <>
            Tokens <Help tip="tokens" about="Tokens" />
          </>
        }
      />
      {loaded.status === "ready" && (
        <dl className="fields">
          <McpAddress address={loaded.value.mcp_url} />
        </dl>
      )}
      {revoked && <p className="notice">Revoked {revoked.name}</p>}
      {action.error && <ErrorBox error={action.error} />}
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.tokens.length === 0 ? (
          <Empty title="No Tokens" />
        ) : (
          <table className="stack account-list">
            <thead>
              <tr>
                <th>Name</th>
                <th>User</th>
                <th>Added</th>
                <th>Ends</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {loaded.value.tokens.map((token) => (
                <tr key={token.id}>
                  <td>{token.name}</td>
                  <td data-label="User">{token.user}</td>
                  <td className="muted" data-label="Added">
                    <When at={token.added_at} />
                  </td>
                  <td className="muted" data-label="Ends">
                    <When at={token.expires_at} />
                  </td>
                  <td className="row-actions">
                    <AskFirst
                      label="Revoke"
                      busyLabel="Revoking…"
                      about={token.name}
                      busy={action.pending}
                      onConfirm={() => revoke(token)}
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
    </>
  );
}

/** The MCP row of a `dl.fields`: the DNS name and `/mcp`, read-only with Copy, as `auth.oidc.redirect_url` is. */
export function McpAddress({ address }: { address: string | null }) {
  return (
    <>
      <dt>MCP</dt>
      {address ? (
        <dd className="copyable">
          <PinnedText name="MCP" text={address} copy />
        </dd>
      ) : (
        <dd className="muted">Off</dd>
      )}
    </>
  );
}

/** `about` names the row in the opener's accessible name. */
function AskFirst(props: { label: string; busyLabel: string; about: string; busy: boolean; onConfirm: () => void }) {
  const { label, busyLabel, about, busy, onConfirm } = props;
  const confirm = useConfirm();
  if (confirm.asking) {
    return (
      <Confirm as="span" action={busy ? busyLabel : label} busy={busy} onConfirm={onConfirm} onBack={confirm.back} />
    );
  }
  return (
    <BinButton opener={confirm.opener} label={`${label} ${about}`} disabled={busy} onClick={() => confirm.ask(true)} />
  );
}
