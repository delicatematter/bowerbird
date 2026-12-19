import { useState, type ReactNode } from "react";
import { call } from "../api";
import { ListHead, PageHead } from "../page-head";
import { Empty, ErrorBox, Loading, When, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { session, signIn } from "../auth";
import { FieldError, PinnedText, RequiredMark, useShown } from "../fields";
import { AddButton, Dialog } from "../form";
import { followSession, type LiveMessage } from "../live";
import type { SessionState, Token, TokenListOutput, User, UserListOutput } from "../types";
import { displayNameProblem, emailProblem, passwordMismatch, passwordProblem, TOKENS_TIP } from "../words";
import { Help } from "../help";

/** Your display name and password, how people sign in and who can, and the Tokens agents got through MCP login. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  const [editing, setEditing] = useState<"name" | "password">();
  const methods = useLoad("session:methods", session, false);
  // While it is off, no password is set (`auth.password_sign_in`).
  const passwords = methods.status === "ready" && methods.value.password_sign_in;
  return (
    <section>
      <PageHead title="Sign-in and Tokens" summary={user.email} />
      <dl className="fields account-rows">
        <dt>Name</dt>
        <dd>
          <span className="user-name">{user.display_name}</span>
          <button type="button" onClick={() => setEditing("name")}>
            Edit
          </button>
        </dd>
        {passwords && (
          <>
            <dt>Password</dt>
            <dd>
              {/* A value like the name's, not a state pill: it read as a button beside Change (#2007). */}
              <span className={user.password ? undefined : "muted"}>{user.password ? "Set" : "Unset"}</span>
              <button type="button" onClick={() => setEditing("password")}>
                {/* Not "Set": that is the state word beside it. */}
                {user.password ? "Change" : "Add"}
              </button>
            </dd>
          </>
        )}
      </dl>
      {editing === "name" && <NameDialog user={user} onChanged={onChanged} onClose={() => setEditing(undefined)} />}
      {editing === "password" && <PasswordDialog user={user} onChanged={onChanged} onClose={() => setEditing(undefined)} />}
      <Users user={user} />
      <Tokens />
    </section>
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

function NameDialog({ user, onChanged, onClose }: { user: User; onChanged: () => void; onClose: () => void }) {
  const [name, setName] = useState(user.display_name ?? "");
  const { pending, error, run } = useAction();
  const dirty = name.trim() !== (user.display_name ?? "");
  const refusal = displayNameProblem(name);
  return (
    <Dialog
      label="Name"
      submit="Save"
      dirty={dirty}
      ready={dirty && name.trim() !== "" && !refusal}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={() =>
        run(
          () => call<User>("user_set", { display_name: name }),
          () => {
            onChanged();
            onClose();
          },
        ).then((worked) => worked && { name: name.trim() })
      }
      onClose={onClose}
    >
      <Row id="display-name" label="Name" required refusal={refusal}>
        <input id="display-name" autoFocus required value={name} onChange={(e) => setName(e.target.value)} />
      </Row>
    </Dialog>
  );
}

/**
 * A new password ends every Session of the user, this one too: the page signs in again with it,
 * then re-reads the session, since a 401 meanwhile may have shown sign-in.
 */
function PasswordDialog({ user, onChanged, onClose }: { user: User; onChanged: () => void; onClose: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const { pending, error, run } = useAction();
  const save = () =>
    run(
      async () => {
        await call<User>("user_set", user.password ? { password: next, current_password: current } : { password: next });
        await signIn(user.email, next);
        followSession();
      },
      () => {
        onChanged();
        onClose();
      },
    ).then((worked) => worked && {});
  return (
    <Dialog
      label="Password"
      submit="Save"
      dirty={current !== "" || next !== "" || again !== ""}
      ready={next !== "" && !passwordProblem(next) && again === next && (!user.password || current !== "")}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={save}
      onClose={onClose}
    >
      {user.password && (
        <Row id="password-current" label="Current password" required>
          <input
            id="password-current"
            type="password"
            autoFocus
            required
            autoComplete="current-password"
            value={current}
            onChange={(e) => setCurrent(e.target.value)}
          />
        </Row>
      )}
      <NewPassword
        id="password-new"
        label="New password"
        value={next}
        again={again}
        required
        autoFocus={!user.password}
        onChange={setNext}
        onAgain={setAgain}
      />
    </Dialog>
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
      <ListHead title="Users" add={<AddButton thing="user" label="Add User" onClick={() => setAdding(true)} />} />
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
        <table className="list stack account-list">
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
  const sso = oidc && `${oidc} (SSO)`;
  return [password_sign_in && "password", sso].filter(Boolean).join(", ");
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
      <h2 className="section-title">
        Tokens <Help text={TOKENS_TIP} about="Tokens" />
      </h2>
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
          <table className="list stack account-list">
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

/** The MCP row of a `dl.fields`: the DNS name and `/mcp`, read-only with Copy, as the Redirect URL row is. */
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
    <button ref={confirm.opener} type="button" aria-label={`${label} ${about}`} disabled={busy} onClick={() => confirm.ask(true)}>
      {label}…
    </button>
  );
}
