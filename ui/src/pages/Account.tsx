import { useState, type FormEvent } from "react";
import { call, type OperationError } from "../api";
import { Empty, ErrorBox, Loading, announceChange, toOperationError, useLoad } from "../common";
import { session } from "../auth";
import type { Token, TokenAddOutput, TokenListOutput, User, UserListOutput } from "../types";
import { dateLabel } from "../words";

/** Your display name, how people sign in and who can, and your Tokens: create, revoke, the value shown once. */
export function Account({ user, onChanged }: { user: User; onChanged: () => void }) {
  return (
    <section>
      <div className="page-head">
        <h1>Sign-in and Tokens</h1>
        <span className="muted">{user.email}</span>
      </div>
      <DisplayName user={user} onChanged={onChanged} />
      <Users />
      <Tokens />
    </section>
  );
}

function DisplayName({ user, onChanged }: { user: User; onChanged: () => void }) {
  const [name, setName] = useState(user.display_name ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const save = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    call<User>("user_set", { display_name: name })
      .then(onChanged)
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return (
    <form className="toolbar" onSubmit={save}>
      <label>
        Display name <input required value={name} onChange={(e) => setName(e.target.value)} />
      </label>
      <button type="submit" disabled={busy || name.trim() === (user.display_name ?? "")}>
        Save
      </button>
      {error && <ErrorBox error={error} />}
    </form>
  );
}

function Users() {
  const methods = useLoad("session:methods", session, false);
  // No Event touches users; `reload` still re-reads.
  const people = useLoad("user_list", () => call<UserListOutput>("user_list", {}), () => false);
  return (
    <>
      <h2 className="section-head">Sign-in</h2>
      {methods.status === "ready" && (
        <dl className="fields">
          <dt>Methods</dt>
          <dd>
            {[methods.value.password && "password", methods.value.oidc && `${methods.value.oidc} (SSO)`]
              .filter(Boolean)
              .join(", ")}
          </dd>
        </dl>
      )}
      {people.status === "loading" && <Loading />}
      {people.status === "failed" && <ErrorBox error={people.error} />}
      {people.status === "ready" && (
        <table>
          <thead>
            <tr>
              <th>Email</th>
              <th>Name</th>
              <th>Signs in</th>
              <th>Added</th>
            </tr>
          </thead>
          <tbody>
            {people.value.users.map((person) => (
              <tr key={person.id}>
                <td>{person.email}</td>
                <td>{person.display_name ?? <span className="muted">–</span>}</td>
                <td>{person.password ? "Password" : "SSO"}</td>
                <td className="muted">{dateLabel(person.added_at)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </>
  );
}

function Tokens() {
  // A function, not `false`: no Event touches Tokens, but `reload` (sent by every action) still re-reads.
  const loaded = useLoad("token_list", () => call<TokenListOutput>("token_list", {}), () => false);
  const [name, setName] = useState("");
  const [created, setCreated] = useState<TokenAddOutput>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();

  const run = (action: Promise<unknown>) => {
    setBusy(true);
    setError(undefined);
    return action
      .then(announceChange)
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  const add = (event: FormEvent) => {
    event.preventDefault();
    setCreated(undefined);
    run(
      call<TokenAddOutput>("token_add", { name: name.trim() }).then((output) => {
        setCreated(output);
        setName("");
      }),
    );
  };
  const revoke = (token: Token) => {
    setCreated(undefined);
    run(call("token_remove", { token_id: token.id }));
  };

  return (
    <>
      <h2 className="section-head">Tokens</h2>
      <form className="toolbar" onSubmit={add}>
        <input placeholder="Name" aria-label="Token name" required value={name} onChange={(e) => setName(e.target.value)} />
        <button type="submit" className="primary" disabled={busy || !name.trim()}>
          Create a Token
        </button>
      </form>
      {created && (
        <div className="token-created" role="status">
          <p>
            <strong>{created.token.name}</strong>: copy it now, it is shown once.
          </p>
          <code>{created.value}</code>
        </div>
      )}
      {error && <ErrorBox error={error} />}
      {loaded.status === "loading" && <Loading />}
      {loaded.status === "failed" && <ErrorBox error={loaded.error} />}
      {loaded.status === "ready" &&
        (loaded.value.tokens.length === 0 ? (
          <Empty title="No Tokens yet" />
        ) : (
          <table>
            <thead>
              <tr>
                <th>Name</th>
                <th>Created</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {loaded.value.tokens.map((token) => (
                <tr key={token.id}>
                  <td>{token.name}</td>
                  <td className="muted">{dateLabel(token.added_at)}</td>
                  <td>
                    <button type="button" className="danger" disabled={busy} onClick={() => revoke(token)}>
                      Revoke
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        ))}
    </>
  );
}
