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
        <p className="muted">
          People sign in{" "}
          {[
            methods.value.password && "with an email and password",
            methods.value.oidc && `through ${methods.value.oidc} (single sign-on)`,
          ]
            .filter(Boolean)
            .join(", or ")}
          , as set under <code>auth</code> in the settings file.
        </p>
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
                <td>{person.display_name ?? <span className="muted">not chosen yet</span>}</td>
                <td>{person.password ? "with a password" : "through single sign-on"}</td>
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
      <p className="muted">
        For agents and the command line: send one as <code>Authorization: Bearer …</code>, or set{" "}
        <code>BOWERBIRD_TOKEN</code> for <code>bowerbird --server</code>. A Token can do anything you can.
      </p>
      <form className="toolbar" onSubmit={add}>
        <input placeholder="What it is for" required value={name} onChange={(e) => setName(e.target.value)} />
        <button type="submit" className="primary" disabled={busy || !name.trim()}>
          Create a Token
        </button>
      </form>
      {created && (
        <div className="token-created" role="status">
          <p>
            <strong>{created.token.name}</strong>: copy it now, it is not shown again.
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
