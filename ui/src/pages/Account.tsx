import { useState } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { session, signIn } from "../auth";
import { RequiredMark } from "../fields";
import { AddButton, Dialog } from "../form";
import { followSession, type LiveMessage } from "../live";
import type { Token, TokenListOutput, User, UserListOutput } from "../types";
import { dateLabel } from "../words";

/** Your display name and password, how people sign in and who can, and the Tokens agents got through MCP login. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  const [editing, setEditing] = useState<"name" | "password">();
  return (
    <section>
      <div className="page-head">
        <h1>Sign-in and Tokens</h1>
        <span className="muted">{user.email}</span>
      </div>
      <dl className="fields account-rows">
        <dt>Name</dt>
        <dd>
          {user.display_name}
          <button type="button" onClick={() => setEditing("name")}>
            Edit
          </button>
        </dd>
        <dt>Password</dt>
        <dd>
          <span className={user.password ? "pill" : "pill pill-off"}>{user.password ? "Set" : "Unset"}</span>
          <button type="button" onClick={() => setEditing("password")}>
            {user.password ? "Change" : "Set"}
          </button>
        </dd>
      </dl>
      {editing === "name" && <NameDialog user={user} onChanged={onChanged} onClose={() => setEditing(undefined)} />}
      {editing === "password" && <PasswordDialog user={user} onChanged={onChanged} onClose={() => setEditing(undefined)} />}
      <Users user={user} />
      <Tokens />
    </section>
  );
}

function NameDialog({ user, onChanged, onClose }: { user: User; onChanged: () => void; onClose: () => void }) {
  const [name, setName] = useState(user.display_name ?? "");
  const { pending, error, run } = useAction();
  const dirty = name.trim() !== (user.display_name ?? "");
  return (
    <Dialog
      label="Name"
      submit="Save"
      dirty={dirty}
      ready={dirty && name.trim() !== ""}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={() =>
        run(
          () => call<User>("user_set", { display_name: name }),
          () => {
            onChanged();
            onClose();
          },
        )
      }
      onClose={onClose}
    >
      <div className="field" data-key="display_name">
        <label className="field-key" htmlFor="display-name">
          <code>display_name</code>
          <RequiredMark when />
        </label>
        <div className="field-value">
          <input id="display-name" autoFocus required value={name} onChange={(e) => setName(e.target.value)} />
        </div>
      </div>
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
    );
  return (
    <Dialog
      label="Password"
      submit="Save"
      dirty={current !== "" || next !== ""}
      ready={next !== ""}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={save}
      onClose={onClose}
    >
      {user.password && (
        <div className="field" data-key="current_password">
          <label className="field-key" htmlFor="password-current">
            <code>current_password</code>
            <RequiredMark when />
          </label>
          <div className="field-value">
            <input
              id="password-current"
              type="password"
              autoFocus
              required
              autoComplete="current-password"
              value={current}
              onChange={(e) => setCurrent(e.target.value)}
            />
          </div>
        </div>
      )}
      <div className="field" data-key="password">
        <label className="field-key" htmlFor="password-new">
          <code>password</code>
          <RequiredMark when />
        </label>
        <div className="field-value">
          <input
            id="password-new"
            type="password"
            autoFocus={!user.password}
            required
            autoComplete="new-password"
            value={next}
            onChange={(e) => setNext(e.target.value)}
          />
        </div>
      </div>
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
      <div className="list-head">
        <h2 className="section-head">Sign-in</h2>
        <AddButton thing="user" label="Add user" onClick={() => setAdding(true)} />
      </div>
      {methods.status === "ready" && (
        <dl className="fields">
          <dt>Methods</dt>
          <dd>{methods.value.oidc ? `password, ${methods.value.oidc} (SSO)` : "password"}</dd>
        </dl>
      )}
      {remove.error && <ErrorBox error={remove.error} />}
      {people.status === "loading" && <Loading />}
      {people.status === "failed" && <ErrorBox error={people.error} />}
      {people.status === "ready" && (
        <table className="list stack">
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
                <td data-label="Name">{person.display_name ?? <span className="muted">–</span>}</td>
                <td className="muted" data-label="Added">
                  {dateLabel(person.added_at)}
                </td>
                <td className="row-actions">
                  {person.id !== user.id && (
                    <AskFirst
                      label="Remove"
                      busyLabel="Removing…"
                      back="Keep"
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
      {adding && <AddUserDialog passwordNeeded={methods.status === "ready" && !methods.value.oidc} onClose={() => setAdding(false)} />}
    </>
  );
}

function AddUserDialog({ passwordNeeded, onClose }: { passwordNeeded: boolean; onClose: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { pending, error, run } = useAction();
  return (
    <Dialog
      label="Add user"
      submit="Add"
      dirty={email !== "" || password !== ""}
      ready={email.trim() !== "" && (!passwordNeeded || password !== "")}
      busy={pending}
      actions={error && <ErrorBox error={error} />}
      onSubmit={() => run(() => call<User>("user_add", password === "" ? { email } : { email, password }), onClose)}
      onClose={onClose}
    >
      <div className="field" data-key="email">
        <label className="field-key" htmlFor="user-email">
          <code>email</code>
          <RequiredMark when />
        </label>
        <div className="field-value">
          <input id="user-email" type="email" autoFocus required autoComplete="off" value={email} onChange={(e) => setEmail(e.target.value)} />
        </div>
      </div>
      <div className="field" data-key="password">
        <label className="field-key" htmlFor="user-password">
          <code>password</code>
          <RequiredMark when={passwordNeeded} />
        </label>
        <div className="field-value">
          <input
            id="user-password"
            type="password"
            required={passwordNeeded}
            autoComplete="new-password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </div>
      </div>
    </Dialog>
  );
}

const tokenChanged = (change: LiveMessage) =>
  change.kind === "event" && ["token_added", "token_revoked"].includes(change.event.name);

function Tokens() {
  const loaded = useLoad("token_list", () => call<TokenListOutput>("token_list", {}), tokenChanged);
  const action = useAction();
  // `token_list` lists valid Tokens only, so the revoked one is named here.
  const [revoked, setRevoked] = useState<Token>();
  const revoke = (token: Token) => action.run(() => call<Token>("token_remove", { token_id: token.id }), setRevoked);

  return (
    <>
      <h2 className="section-head">Tokens</h2>
      {loaded.status === "ready" && <McpAddress address={loaded.value.mcp_url} />}
      {revoked && <p className="notice">Revoked {revoked.name}</p>}
      {action.error && <ErrorBox error={action.error} />}
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.tokens.length === 0 ? (
          <Empty title="No Tokens" />
        ) : (
          <table className="list stack">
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
                    {dateLabel(token.added_at)}
                  </td>
                  <td className="muted" data-label="Ends">
                    {dateLabel(token.expires_at)}
                  </td>
                  <td>
                    <AskFirst
                      label="Revoke"
                      busyLabel="Revoking…"
                      back="Keep it"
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

function McpAddress({ address }: { address: string | null }) {
  const [copied, setCopied] = useState(false);
  const copy = (text: string) => {
    void navigator.clipboard.writeText(text).then(() => setCopied(true));
  };
  return (
    <dl className="fields">
      <dt>MCP</dt>
      {address ? (
        <dd className="copyable">
          <code>{address}</code>
          <button type="button" onClick={() => copy(address)}>
            {copied ? "Copied" : "Copy"}
          </button>
        </dd>
      ) : (
        <dd className="muted">Off</dd>
      )}
    </dl>
  );
}

function AskFirst(props: { label: string; busyLabel: string; back: string; busy: boolean; onConfirm: () => void }) {
  const { label, busyLabel, back, busy, onConfirm } = props;
  const confirm = useConfirm();
  if (confirm.asking) {
    return (
      <Confirm as="span" back={back} busy={busy} onBack={confirm.back}>
        <button type="button" className="danger" disabled={busy} onClick={onConfirm}>
          {busy ? busyLabel : label}
        </button>
      </Confirm>
    );
  }
  return (
    <button ref={confirm.opener} type="button" className="danger" disabled={busy} onClick={() => confirm.ask(true)}>
      {label}…
    </button>
  );
}
