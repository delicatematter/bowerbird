import { useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { agent, consent, setup, signIn, startOidc, type SessionState } from "../auth";
import { ErrorBox, Loading, toOperationError, useLoad } from "../common";
import type { User } from "../types";

/** A small centred card: the pages shown before the app. */
function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className="sign-in">
      <div className="sign-in-card">
        <p className="brand">
          <i className="port" aria-hidden="true" />
          Bowerbird
        </p>
        <h1>{title}</h1>
        {children}
      </div>
    </main>
  );
}

/** Runs `action` on submit, showing its error; `done` after it succeeds. */
function useSubmit(action: () => Promise<unknown>, done: () => void) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    action()
      .then(done)
      .catch((e: unknown) => setError(toOperationError(e)))
      .finally(() => setBusy(false));
  };
  return { busy, error, submit };
}

/** Where every address leads while nobody can sign in yet. */
export const SETUP_PAGE = "/setup";

/** The first person, by email and password or through the provider; nothing else works until then. */
export function Setup({ state, onDone }: { state: SessionState; onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, submit } = useSubmit(() => setup(email, password), onDone);
  return (
    <Card title="Set up Bowerbird">
      {state.password && (
        <form className="sign-in-form" onSubmit={submit}>
          <label>
            Your email
            <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
          </label>
          <label>
            Password
            <input
              type="password"
              autoComplete="new-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
            <span className="hint muted">Any password works</span>
          </label>
          {error && <ErrorBox error={error} />}
          <button type="submit" className="primary" disabled={busy}>
            Create and sign in
          </button>
        </form>
      )}
      {state.oidc ? (
        <>
          {state.password && <p className="or muted">or</p>}
          <OidcButton provider={state.oidc} />
        </>
      ) : null}
    </Card>
  );
}

export function SignIn({ state, onDone }: { state: SessionState; onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, submit } = useSubmit(() => signIn(email, password), onDone);
  // A failed OIDC sign-in comes back with ?error=.
  const oidcError = new URLSearchParams(location.search).get("error");
  return (
    <Card title="Sign in">
      {oidcError && <ErrorBox error={{ kind: "unauthenticated", message: oidcError }} />}
      {state.password && (
        <form className="sign-in-form" onSubmit={submit}>
          <label>
            Email
            <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
          </label>
          <label>
            Password
            <input
              type="password"
              autoComplete="current-password"
              required
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </label>
          {error && <ErrorBox error={error} />}
          <button type="submit" className="primary" disabled={busy}>
            Sign in
          </button>
        </form>
      )}
      {state.oidc && <OidcButton provider={state.oidc} />}
    </Card>
  );
}

function OidcButton({ provider }: { provider: string }) {
  const [error, setError] = useState<OperationError>();
  const start = () => startOidc().catch((e: unknown) => setError(toOperationError(e)));
  return (
    <>
      {error && <ErrorBox error={error} />}
      <button type="button" onClick={start}>
        Sign in with {provider}
      </button>
    </>
  );
}

/** Asked once, at a user's first sign-in. */
export function ChooseName({ user, onDone }: { user: User; onDone: () => void }) {
  const [name, setName] = useState("");
  const { busy, error, submit } = useSubmit(() => call("user_set", { display_name: name }), onDone);
  return (
    <Card title="Welcome">
      <p className="muted">{user.email}</p>
      <form className="sign-in-form" onSubmit={submit}>
        <label>
          Display name
          <input autoComplete="nickname" required autoFocus value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        {error && <ErrorBox error={error} />}
        <button type="submit" className="primary" disabled={busy}>
          Continue
        </button>
      </form>
    </Card>
  );
}

/** MCP login's authorization page: the agent asking, then Allow or Deny. */
export const AUTHORIZE_PAGE = "/authorize";

export function Consent({ user }: { user: User }) {
  const request = location.search.slice(1);
  const asking = useLoad(`authorize:${request}`, () => agent(request), false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<OperationError>();
  const answer = (allow: boolean) => {
    setBusy(true);
    setError(undefined);
    consent(request, allow).catch((e: unknown) => {
      setError(toOperationError(e));
      setBusy(false);
    });
  };
  if (asking.status === "loading") return <Loading />;
  if (asking.status === "failed") {
    return <ErrorBox error={asking.error} />;
  }
  const { name, host, redirect_host } = asking.value;
  return (
    <Card title={name}>
      <dl className="fields">
        <dt>From</dt>
        <dd>{host}</dd>
        <dt>Returns to</dt>
        <dd>{redirect_host}</dd>
        <dt>As</dt>
        <dd>{user.email}</dd>
      </dl>
      {error && <ErrorBox error={error} />}
      <div className="consent-actions">
        <button type="button" className="primary" disabled={busy} onClick={() => answer(true)}>
          Allow
        </button>
        <button type="button" disabled={busy} onClick={() => answer(false)}>
          Deny
        </button>
      </div>
    </Card>
  );
}
