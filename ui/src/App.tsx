import { useEffect, useState } from "react";
import logo from "../../assets/brand/logo.svg";
import { SIGNED_OUT, call } from "./api";
import { session, signOut, type SessionState } from "./auth";
import { Empty, ErrorBox, Loading, forgetLoaded, toOperationError, useLoad } from "./common";
import { startLive, useLiveDown } from "./live";
import { Account } from "./pages/Account";
import { Activity } from "./pages/Activity";
import { AddWant } from "./pages/AddWant";
import { Config } from "./pages/Config";
import { Library } from "./pages/Library";
import { Profiles } from "./pages/Profiles";
import { ChooseName, Setup, SignIn } from "./pages/SignIn";
import { TitlePage } from "./pages/TitlePage";
import { WantPage } from "./pages/WantPage";
import { Wants } from "./pages/Wants";
import { Warnings } from "./pages/Warnings";
import { Link, navigate, useLocation } from "./router";
import type { User, WarningListOutput } from "./types";

/** Setup, sign-in or the display-name prompt until someone is signed in with a name. */
export function App() {
  const [version, setVersion] = useState(0);
  const recheck = () => setVersion((n) => n + 1);
  const loaded = useLoad(`session:${version}`, session, false);
  useEffect(() => {
    window.addEventListener(SIGNED_OUT, recheck);
    return () => window.removeEventListener(SIGNED_OUT, recheck);
  }, []);
  const signedIn = () => {
    if (location.pathname === "/sign-in") navigate("/");
    recheck();
  };
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const state: SessionState = loaded.value;
  if (state.setup) return <Setup onDone={signedIn} />;
  if (!state.user) return <SignIn state={state} onDone={signedIn} />;
  if (!state.user.display_name) return <ChooseName user={state.user} onDone={recheck} />;
  return <Shell user={state.user} onChanged={recheck} />;
}

function Shell({ user, onChanged }: { user: User; onChanged: () => void }) {
  const { path } = useLocation();
  useEffect(startLive, []);
  const down = useLiveDown();
  const on = (prefix: string) => (path === prefix || path.startsWith(`${prefix}/`) ? "on" : undefined);
  return (
    <>
      <header className="site-header">
        <Link to="/" className="brand">
          <img src={logo} alt="" />
          Bowerbird
        </Link>
        <nav>
          <Link to="/" className={path === "/" || path.startsWith("/titles/") ? "on" : undefined}>
            Library
          </Link>
          <Link to="/wants" className={on("/wants")}>
            Wants
          </Link>
          <Link to="/profiles" className={on("/profiles")}>
            Profiles
          </Link>
          <Link to="/activity" className={on("/activity")}>
            Activity
          </Link>
          <Link to="/config" className={path === "/config" ? "on" : undefined}>
            Config
          </Link>
          <WarningBadge path={path} />
        </nav>
        <Link to="/add" className="add-want">
          Add
        </Link>
        <span className="account">
          <Link to="/account" className={path === "/account" ? "on" : undefined}>
            {user.display_name}
          </Link>
          <SignOut onDone={onChanged} />
        </span>
      </header>
      {down && (
        <p className="live-down" role="status">
          Lost touch with Bowerbird; reconnecting. Pages still refresh every so often.
        </p>
      )}
      <main>
        {path === "/account" ? <Account user={user} onChanged={onChanged} /> : <Page path={path} />}
      </main>
    </>
  );
}

function SignOut({ onDone }: { onDone: () => void }) {
  const [failed, setFailed] = useState<string>();
  const run = () =>
    signOut().then(
      () => {
        forgetLoaded();
        navigate("/");
        onDone();
      },
      (e: unknown) => setFailed(toOperationError(e).message),
    );
  return (
    <button type="button" onClick={run} title={failed}>
      Sign out
    </button>
  );
}

/** How many Warnings wait for an answer, linking to them; nothing when none does. */
function WarningBadge({ path }: { path: string }) {
  const loaded = useLoad(
    "warning_list",
    () => call<WarningListOutput>("warning_list", {}),
    (change) => change.kind === "event" && change.event.name.startsWith("warning_"),
  );
  const count = loaded.status === "ready" ? loaded.value.warnings.length : 0;
  if (count === 0) return null;
  return (
    <Link to="/warnings" className={path === "/warnings" ? "help-badge on" : "help-badge"}>
      {count} {count === 1 ? "warning" : "warnings"}
    </Link>
  );
}

function Page({ path }: { path: string }) {
  if (path === "/") return <Library />;
  if (path === "/wants") return <Wants />;
  if (path === "/add") return <AddWant />;
  if (path === "/activity") return <Activity />;
  if (path === "/config") return <Config />;
  if (path === "/profiles") return <Profiles />;
  if (path === "/warnings") return <Warnings />;
  const title = /^\/titles\/(title_[0-9A-Za-z]+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={title[1]} />;
  const want = /^\/wants\/(want_[0-9A-Za-z]+)$/.exec(path);
  if (want?.[1]) return <WantPage key={want[1]} wantId={want[1]} />;
  return (
    <Empty title="No page here">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}
