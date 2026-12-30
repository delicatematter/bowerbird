import { useState, type FormEvent, type ReactNode } from "react";
import { call, type OperationError } from "../api";
import { ButtonPrimary } from "../button";
import { agent, consent, setup, signIn, startOidc, type Checked } from "../auth";
import { anyLoading, ErrorBox, Loading, toOperationError, useAction, useLoad } from "../common";
import type { SessionState, User } from "../types";
import { FieldError } from "../fields";
import { Help, tipText } from "../help";
import { FormHold, SubmitButton, useFormHold, useRefusal } from "../form-hold";
import { Link } from "../router";
import { NEW_TOKEN_SCOPES, ScopeNeeded, ScopeTicks } from "../scope-ticks";
import { TOKEN_LIFETIME, useSettings } from "../settings";
import { at } from "../tree";
import { displayNameProblem, emailProblem, passwordMismatch, passwordProblem, REQUIRED, spanLabel } from "../words";

/** A small centered card: the pages shown before the app. */
export function Card({ title, children }: { title: string; children: ReactNode }) {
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
 * Runs `work` on submit, showing its error; `done` after it succeeds. While a field is refused it sends nothing, and
 * every refusal shows: the forms take no browser bubbles.
 */
function useSubmit(work: () => Promise<unknown>, done: () => void) {
  const { pending: busy, error, run } = useAction();
  const hold = useFormHold();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    hold.attempt(true);
    if (!hold.held) run(work, done);
  };
  return { busy, error, submit, hold };
}

/** A label over its input, and the input's refusal under it: an empty one's is Required. */
function Labeled({ label, typed, refusal, children }: { label: string; typed: string; refusal?: string; children: ReactNode }) {
  const [shown, leave] = useRefusal(typed.trim() === "" ? REQUIRED : refusal, typed);
  return (
    <label onBlur={leave}>
      {label}
      {children}
      {shown && <FieldError>{shown}</FieldError>}
    </label>
  );
}

/** Where every address leads while nobody can sign in yet. */
export const SETUP_PAGE = "/setup";

/** The first person, by email and password or through the provider; nothing else works until then. */
export function Setup({ state, onDone }: { state: SessionState; onDone: () => void }) {
  return (
    <Card title="Set up Bowerbird">
      <ProxyTrouble state={state} />
      {state.password_sign_in && <SetupForm onDone={onDone} />}
      {state.oidc_button !== "absent" && state.password_sign_in && <p className="or muted">or</p>}
      <OidcButton state={state} />
    </Card>
  );
}

function SetupForm({ onDone }: { onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const { busy, error, submit, hold } = useSubmit(() => setup(email, password), onDone);
  return (
    <form className="sign-in-form" noValidate onSubmit={submit}>
      <FormHold hold={hold}>
        <Labeled label="Your email" typed={email} refusal={emailProblem(email)}>
          <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
        </Labeled>
        <Labeled label="Password" typed={password} refusal={passwordProblem(password)}>
          <input type="password" autoComplete="new-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
        </Labeled>
        <Labeled label="Confirm password" typed={again} refusal={passwordMismatch(password, again)}>
          <input type="password" autoComplete="new-password" required value={again} onChange={(e) => setAgain(e.target.value)} />
        </Labeled>
        {error && <ErrorBox error={error} />}
        <SubmitButton disabled={busy}>Create and sign in</SubmitButton>
      </FormHold>
    </form>
  );
}

/** Where the provider sends a person back to. */
export const SIGN_IN_PAGE = "/sign-in";

export function SignIn({ state, onDone }: { state: Checked; onDone: () => void }) {
  return (
    <Card title="Sign in">
      {state.oidcFailed && <ErrorBox error={{ kind: "unauthenticated", message: state.oidcFailed }} />}
      <ProxyTrouble state={state} />
      {state.password_sign_in && <SignInForm onDone={onDone} />}
      <OidcButton state={state} />
    </Card>
  );
}

function SignInForm({ onDone }: { onDone: () => void }) {
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const { busy, error, submit, hold } = useSubmit(() => signIn(email, password), onDone);
  return (
    <form className="sign-in-form" noValidate onSubmit={submit}>
      <FormHold hold={hold}>
        <Labeled label="Email" typed={email}>
          <input type="email" autoComplete="username" required autoFocus value={email} onChange={(e) => setEmail(e.target.value)} />
        </Labeled>
        <Labeled label="Password" typed={password}>
          <input type="password" autoComplete="current-password" required value={password} onChange={(e) => setPassword(e.target.value)} />
        </Labeled>
        {error && <ErrorBox error={error} />}
        {/* Never off: a password manager's fill may reach the page only at the press. */}
        <button type="submit" className="primary" disabled={busy}>
          Sign in
        </button>
      </FormHold>
    </form>
  );
}

/** Nothing until setup is finished, unless password sign-in is off. */
function OidcButton({ state }: { state: SessionState }) {
  const [error, setError] = useState<OperationError>();
  const start = () => startOidc().catch((e: unknown) => setError(toOperationError(e)));
  if (state.oidc_button === "absent") return null;
  const disabled = state.oidc_button === "disabled";
  return (
    <>
      {error && <ErrorBox error={error} />}
      <div>
        <button type="button" disabled={disabled} onClick={start}>
          Sign in with {state.oidc}
        </button>{" "}
        {disabled && <Help tip="auth.oidc_lets_nobody_in" about={`Sign in with ${state.oidc}`} />}
      </div>
    </>
  );
}

/** Why the proxy signed nobody in, or with passwords off the way to it. */
function ProxyTrouble({ state }: { state: SessionState }) {
  if (state.user) return null;
  if (state.proxy_refused) return <ErrorBox error={{ kind: "unauthenticated", message: state.proxy_refused }} />;
  if (!state.proxy || state.password_sign_in) return null;
  const words = `Open through ${state.proxy}`;
  if (!state.proxy_address) return <p>{words}</p>;
  return (
    <div>
      <a className="button" href={state.proxy_address}>
        {words}
      </a>
    </div>
  );
}

/** Asked once, at a user's first sign-in. */
export function ChooseName({ user, onDone }: { user: User; onDone: () => void }) {
  const [name, setName] = useState("");
  const { busy, error, submit, hold } = useSubmit(() => call("user_set", { display_name: name }), onDone);
  return (
    <Card title="Welcome">
      <p className="muted">{user.email}</p>
      <form className="sign-in-form" noValidate onSubmit={submit}>
        <FormHold hold={hold}>
          <Labeled label="Name" typed={name} refusal={displayNameProblem(name)}>
            <input autoComplete="nickname" required autoFocus value={name} onChange={(e) => setName(e.target.value)} />
          </Labeled>
          {error && <ErrorBox error={error} />}
          <SubmitButton disabled={busy}>Continue</SubmitButton>
        </FormHold>
      </form>
    </Card>
  );
}

/** MCP login's authorization page: the agent asking, what it may do, then Allow or Deny. */
export const AUTHORIZE_PAGE = "/authorize";

export function Consent({ user }: { user: User }) {
  const request = location.search.slice(1);
  const asking = useLoad(`authorize:${request}`, () => agent(request), false);
  const { pending: busy, error, run } = useAction();
  const [scopes, setScopes] = useState(NEW_TOKEN_SCOPES);
  const [allowed, setAllowed] = useState(false);
  const answer = (allow: boolean) => {
    setAllowed(allow);
    void run(() => consent(request, allow, allow ? scopes : []));
  };
  const settings = useSettings();
  if (anyLoading(asking, settings)) return <Loading />;
  if (asking.status !== "ready") {
    return (
      <Card title="Connect an agent">
        {asking.status === "failed" && (asking.error.kind === "not_found" ? <p>{tipText("auth.oidc_needs_name")}</p> : <ErrorBox error={asking.error} />)}
        <Link className="button" to="/">
          Library
        </Link>
      </Card>
    );
  }
  const lasts = settings.status === "ready" ? at(settings.value.values, TOKEN_LIFETIME) : undefined;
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
        {typeof lasts === "string" && (
          <>
            <dt>Ends after</dt>
            <dd>{spanLabel(lasts)}</dd>
          </>
        )}
      </dl>
      <ScopeTicks scopes={scopes} disabled={busy} onChange={setScopes} />
      {error && <ErrorBox error={error} />}
      <div className="consent-actions">
        <ButtonPrimary disabled={busy || scopes.length === 0} onClick={() => answer(true)}>
          {busy && allowed ? "Allowing…" : "Allow"}
        </ButtonPrimary>
        <button type="button" disabled={busy} onClick={() => answer(false)}>
          Deny
        </button>
        <ScopeNeeded scopes={scopes} />
      </div>
    </Card>
  );
}
