import { useState, type FormEvent, type ReactNode } from "react";
import logo from "../../../assets/brand/logo.svg";
import { call, type OperationError } from "../api";
import { OIDC_START, setup, signIn, type SessionState } from "../auth";
import { ErrorBox, toOperationError } from "../common";
import type { User } from "../types";

/** A small centred card: the pages shown before the app. */
function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className="sign-in">
      <div className="sign-in-card">
        <p className="brand">
          <img src={logo} alt="" />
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

export function Setup({ onDone }: { onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, submit } = useSubmit(() => setup(email, name, password), onDone);
  return (
    <Card title="Set up">
      <p className="muted">Create the first user. Anyone signed in can do everything.</p>
      <form className="sign-in-form" onSubmit={submit}>
        <label>
          Email
          <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
        </label>
        <label>
          Display name
          <input autoComplete="nickname" required value={name} onChange={(e) => setName(e.target.value)} />
        </label>
        <label>
          Password <span className="muted">(at least 8 characters)</span>
          <input
            type="password"
            autoComplete="new-password"
            required
            minLength={8}
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </label>
        {error && <ErrorBox error={error} />}
        <button type="submit" className="primary" disabled={busy}>
          Create and sign in
        </button>
      </form>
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
      {state.oidc && (
        <a className="button" href={OIDC_START}>
          Sign in with {state.oidc}
        </a>
      )}
    </Card>
  );
}

/** Asked once, at a user's first sign-in. */
export function ChooseName({ user, onDone }: { user: User; onDone: () => void }) {
  const [name, setName] = useState("");
  const { busy, error, submit } = useSubmit(() => call("user_set", { display_name: name }), onDone);
  return (
    <Card title="Welcome">
      <p className="muted">
        Signed in as {user.email}. What should Bowerbird call you? You can change it later.
      </p>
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
