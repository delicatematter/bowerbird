import { useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { agent, consent, setup, signIn, startOidc } from "../auth";
import { ErrorBox, Loading, toOperationError, useAction, useLoad } from "../common";
import type { SessionState, User } from "../types";
import { FieldError, useShown } from "../fields";
import { displayNameProblem, emailProblem, passwordMismatch, passwordProblem, REQUIRED } from "../words";

/** A small centered card: the pages shown before the app. */
function Card({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className="sign-in">
      <div className="sign-in-card">
        <p className="brand">
          <img src="/bowerbird-icon.svg" alt="" width="26" height="26" />
          Bowerbird
        </p>
        <h1>{title}</h1>
        {children}
      </div>
    </main>
  );
}

/**
 * Runs `work` on submit, showing its error; `done` after it succeeds. A submit with a value in `needed` empty sends
 * nothing, and `missing` then says Required under that field: the forms take no browser bubbles (#1886). With `valid`
 * false it sends nothing either, and every refusal shows: the button is never off, so a click always says why.
 */
function useSubmit(work: () => Promise<unknown>, done: () => void, needed: string[], valid = true) {
  const { pending: busy, error, run } = useAction();
  const [tried, setTried] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (valid && needed.every((value) => value.trim() !== "")) run(work, done);
  };
  const missing = (value: string) => (tried && value.trim() === "" ? REQUIRED : undefined);
  return { busy, error, submit, missing, tried };
}

/** A label over its input, and the input's refusal under it. */
function Labeled({ label, refusal, tried, children }: { label: string; refusal?: string; tried: boolean; children: ReactNode }) {
  const [shown, leave] = useShown(tried);
  return (
    <label onBlur={leave}>
      {label}
      {children}
      {shown && refusal && <FieldError>{refusal}</FieldError>}
    </label>
  );
}

/** Where every address leads while nobody can sign in yet. */
export const SETUP_PAGE = "/setup";

/** The first person, by email and password or through the provider; nothing else works until then. */
export function Setup({ state, onDone }: { state: SessionState; onDone: () => void }) {
  return (
    <Card title="Set up Bowerbird">
      {state.password_sign_in && <SetupForm onDone={onDone} />}
      {state.oidc && state.password_sign_in && <p className="or muted">or</p>}
      {state.oidc && <OidcButton provider={state.oidc} />}
    </Card>
  );
}

function SetupForm({ onDone }: { onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const valid = emailProblem(email) === undefined && passwordProblem(password) === undefined && passwordMismatch(password, again) === undefined;
  const { busy, error, submit, missing, tried } = useSubmit(() => setup(email, password), onDone, [email, password, again], valid);
  return (
    <form className="sign-in-form steady" noValidate onSubmit={submit}>
      <Labeled label="Your email" tried={tried} refusal={missing(email) ?? (email.trim() === "" ? undefined : emailProblem(email))}>
        <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
      </Labeled>
      <Labeled label="Password" tried={tried} refusal={missing(password) ?? passwordProblem(password)}>
        <input type="password" autoComplete="new-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
      </Labeled>
      <Labeled label="Confirm password" tried={tried} refusal={missing(again) ?? passwordMismatch(password, again)}>
        <input type="password" autoComplete="new-password" required value={again} onChange={(e) => setAgain(e.target.value)} />
      </Labeled>
      {error && <ErrorBox error={error} />}
      <button type="submit" className="primary" disabled={busy}>
        Create and sign in
      </button>
    </form>
  );
}

export function SignIn({ state, onDone }: { state: SessionState; onDone: () => void }) {
  // A failed OIDC sign-in comes back with ?error=.
  const oidcError = new URLSearchParams(location.search).get("error");
  return (
    <Card title="Sign in">
      {oidcError && <ErrorBox error={{ kind: "unauthenticated", message: oidcError }} />}
      {state.password_sign_in && <SignInForm onDone={onDone} />}
      {state.oidc && <OidcButton provider={state.oidc} />}
    </Card>
  );
}

function SignInForm({ onDone }: { onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, submit, missing, tried } = useSubmit(() => signIn(email, password), onDone, [email, password]);
  return (
    <form className="sign-in-form steady" noValidate onSubmit={submit}>
      <Labeled label="Email" tried={tried} refusal={missing(email)}>
        <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
      </Labeled>
      <Labeled label="Password" tried={tried} refusal={missing(password)}>
        <input type="password" autoComplete="current-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
      </Labeled>
      {error && <ErrorBox error={error} />}
      <button type="submit" className="primary" disabled={busy}>
        Sign in
      </button>
    </form>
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
  const { busy, error, submit, missing, tried } = useSubmit(() => call("user_set", { display_name: name }), onDone, [name]);
  const refusal = displayNameProblem(name);
  return (
    <Card title="Welcome">
      <p className="muted">{user.email}</p>
      <form className="sign-in-form steady" noValidate onSubmit={submit}>
        <Labeled label="Name" tried={tried} refusal={missing(name) ?? refusal}>
          <input autoComplete="nickname" required autoFocus value={name} onChange={(e) => setName(e.target.value)} />
        </Labeled>
        {error && <ErrorBox error={error} />}
        <button type="submit" className="primary" disabled={busy || refusal !== undefined}>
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
  const { pending: busy, error, run } = useAction();
  const answer = (allow: boolean) => run(() => consent(request, allow));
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
