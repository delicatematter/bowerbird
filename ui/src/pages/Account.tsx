import { useState, type FormEvent } from "react";
import { call } from "../api";
import { Empty, ErrorBox, Loading, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { session, signIn } from "../auth";
import { followSession, type LiveMessage } from "../live";
import type { Token, TokenListOutput, User, UserListOutput } from "../types";
import { dateLabel } from "../words";

/** Your display name and password, how people sign in and who can, and the Tokens agents got through MCP login. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  return (
    <section>
      <div className="page-head">
        <h1>Sign-in and Tokens</h1>
        <span className="muted">{user.email}</span>
      </div>
      <div className="account-rows">
        <DisplayName user={user} onChanged={onChanged} />
        <Password user={user} onChanged={onChanged} />
      </div>
      <Users user={user} />
      <Tokens />
    </section>
  );
}

function DisplayName({ user, onChanged }: { user: User; onChanged: () => void }) {
  const [name, setName] = useState(user.display_name ?? "");
  const { pending: busy, error, run } = useAction();
  const save = (event: FormEvent) => {
    event.preventDefault();
    run(() => call<User>("user_set", { display_name: name }), onChanged);
  };
  return (
    <form className="toolbar" onSubmit={save}>
      <label htmlFor="display-name">Display name</label>
      <input id="display-name" required value={name} onChange={(e) => setName(e.target.value)} />
      <button type="submit" disabled={busy || name.trim() === (user.display_name ?? "")}>
        Save
      </button>
      {error && <ErrorBox error={error} />}
    </form>
  );
}

/**
 * A new password ends every Session of the user, this one too: the page signs in again with it,
 * then re-reads the session, since a 401 meanwhile may have shown sign-in.
 */
function Password({ user, onChanged }: { user: User; onChanged: () => void }) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const { pending: busy, error, run } = useAction();
  const save = (event: FormEvent) => {
    event.preventDefault();
    run(async () => {
      await call<User>("user_set", user.password ? { password: next, current_password: current } : { password: next });
      await signIn(user.email, next);
      followSession();
    }, () => {
      setCurrent("");
      setNext("");
      onChanged();
    });
  };
  return (
    <form className="toolbar" onSubmit={save}>
      <label htmlFor={user.password ? "password-current" : "password-new"}>Password</label>
      {user.password && (
        <input
          id="password-current"
          type="password"
          required
          autoComplete="current-password"
          placeholder="Current"
          value={current}
          onChange={(e) => setCurrent(e.target.value)}
        />
      )}
      <input
        id="password-new"
        aria-label="New password"
        type="password"
        required
        autoComplete="new-password"
        placeholder="New"
        value={next}
        onChange={(e) => setNext(e.target.value)}
      />
      <button type="submit" disabled={busy || next === ""}>
        Save
      </button>
      {error && <ErrorBox error={error} />}
    </form>
  );
}

const userChanged = (change: LiveMessage) =>
  change.kind === "event" && ["user_added", "user_changed"].includes(change.event.name);

function Users({ user }: { user: User }) {
  const methods = useLoad("session:methods", session, false);
  const people = useLoad("user_list", () => call<UserListOutput>("user_list", {}), userChanged);
  const remove = useAction();
  return (
    <>
      <h2 className="section-head">Sign-in</h2>
      {methods.status === "ready" && (
        <dl className="fields">
          <dt>Methods</dt>
          <dd>
            {methods.value.oidc ? `password, ${methods.value.oidc} (SSO)` : "password"}
          </dd>
        </dl>
      )}
      {remove.error && <ErrorBox error={remove.error} />}
      {people.status === "loading" && <Loading />}
      {people.status === "failed" && <ErrorBox error={people.error} />}
      {people.status === "ready" && (
        <table className="stack">
          <thead>
            <tr>
              <th>Email</th>
              <th>Name</th>
              <th>Signs in</th>
              <th>Added</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {people.value.users.map((person) => (
              <tr key={person.id}>
                <td>{person.email}</td>
                <td data-label="Name">{person.display_name ?? <span className="muted">–</span>}</td>
                <td data-label="Signs in">{person.password ? "Password" : "SSO"}</td>
                <td className="muted" data-label="Added">
                  {dateLabel(person.added_at)}
                </td>
                <td>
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
      <AddUser passwordNeeded={methods.status === "ready" && !methods.value.oidc} />
    </>
  );
}

function AddUser({ passwordNeeded }: { passwordNeeded: boolean }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { pending: busy, error, run } = useAction();
  const add = (event: FormEvent) => {
    event.preventDefault();
    run(
      () => call<User>("user_add", password === "" ? { email } : { email, password }),
      () => {
        setEmail("");
        setPassword("");
      },
    );
  };
  return (
    <form className="toolbar" onSubmit={add}>
      <input
        aria-label="Email"
        type="email"
        required
        autoComplete="off"
        placeholder="Email"
        value={email}
        onChange={(e) => setEmail(e.target.value)}
      />
      <input
        aria-label="Password"
        type="password"
        required={passwordNeeded}
        autoComplete="new-password"
        placeholder="Password"
        value={password}
        onChange={(e) => setPassword(e.target.value)}
      />
      <button type="submit" disabled={busy || email.trim() === ""}>
        Add user
      </button>
      {error && <ErrorBox error={error} />}
    </form>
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
          <table className="stack">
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
        <dd className="recipient">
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
