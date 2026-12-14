import { useEffect, useState } from "react";
import { SESSION_KEY, SIGNED_OUT, call } from "./api";
import { session, signOut } from "./auth";
import { ErrorBox, Loading, NotFound, forgetLoaded, toOperationError, useLoad } from "./common";
import { startLive, useRestartLine } from "./live";
import { Activity } from "./pages/Activity";
import { Compare } from "./pages/Compare";
import { COMPARE_PATH } from "./compare";
import { showsCompare } from "./nav";
import { Library } from "./pages/Library";
import { ProfilePage } from "./pages/Profiles";
import { TrackerPage } from "./pages/TrackerPage";
import { AUTHORIZE_PAGE, ChooseName, Consent, SETUP_PAGE, Setup, SignIn } from "./pages/SignIn";
import { TitlePage, type LitTab } from "./pages/TitlePage";
import { WantPage } from "./pages/WantPage";
import { Wants } from "./pages/Wants";
import { FIRST_SETTINGS, SettingsLayout, SettingsSubpage, isSettingsPage, useWaiting } from "./pages/Settings";
import { WarningPage } from "./pages/Warnings";
import { Link, navigate, redirect, useLocation } from "./router";
import { SearchBar } from "./search";
import { ONBOARDING_PATH, opensOnboarding } from "./onboarding";
import { Onboarding, loadOnboarding, onboardingChanged } from "./pages/Onboarding";
import type { Mode, SessionState, SystemInfoOutput, User } from "./types";
import { Help } from "./help";
import { useUnmatched } from "./unmatched";
import { unmatchedWords } from "./words";

/** Setup, sign-in or the display-name prompt until someone is signed in with a name. */
export function App() {
  const [version, setVersion] = useState(0);
  const recheck = () => setVersion((n) => n + 1);
  const loaded = useLoad(`session:${version}`, session, false);
  useEffect(() => {
    // Another tab signed in or out.
    const onStorage = (event: StorageEvent) => {
      if (event.key === SESSION_KEY || event.key === null) recheck();
    };
    window.addEventListener(SIGNED_OUT, recheck);
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(SIGNED_OUT, recheck);
      window.removeEventListener("storage", onStorage);
    };
  }, []);
  const signedIn = () => {
    if (location.pathname === "/sign-in") navigate("/");
    recheck();
  };
  const { path } = useLocation();
  const setupNeeded = loaded.status === "ready" ? loaded.value.setup : undefined;
  // While no user exists every address is the setup page; once one does, it leads to the Library.
  useEffect(() => {
    if (setupNeeded === true && path !== SETUP_PAGE) redirect(SETUP_PAGE);
    if (setupNeeded === false && path === SETUP_PAGE) redirect("/");
  }, [setupNeeded, path]);
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const state: SessionState = loaded.value;
  if (state.setup) return <Setup state={state} onDone={recheck} />;
  if (!state.user) return <SignIn state={state} onDone={signedIn} />;
  if (!state.user.display_name) return <ChooseName user={state.user} onDone={recheck} />;
  if (path === AUTHORIZE_PAGE) return <Consent user={state.user} />;
  return <Shell user={state.user} onChanged={recheck} />;
}

function Shell({ user, onChanged }: { user: User; onChanged: () => void }) {
  const { path } = useLocation();
  useEffect(startLive, []);
  const line = useRestartLine();
  const onboarding = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const opens = onboarding.status === "ready" && opensOnboarding(onboarding.value, path);
  useEffect(() => {
    if (opens) redirect(ONBOARDING_PATH);
  }, [opens]);
  useEffect(() => {
    if (path === "/settings") redirect(FIRST_SETTINGS + location.search);
  }, [path]);
  const mode = useMode();
  const [titleTab, setTitleTab] = useState<LitTab>();
  const tab = titleTab !== undefined && path === `/titles/${titleTab.titleId}` ? titleTab.tab : undefined;
  const on = (prefix: string) => (path === prefix || path.startsWith(`${prefix}/`) ? "on" : undefined);
  return (
    <>
      <header className="site-header">
        <Link to="/" className="brand">
          <i className="port" aria-hidden="true" />
          Bowerbird
        </Link>
        <nav>
          <LibraryLink className={path === "/" || tab === "library" ? "on" : undefined} />
          <Link to="/wants" className={tab === "wants" ? "on" : on("/wants")}>
            Wants
          </Link>
          {mode && showsCompare(mode) ? (
            <Link to={COMPARE_PATH} className={on(COMPARE_PATH)}>
              Compare
            </Link>
          ) : (
            <Link to="/activity" className={on("/activity")}>
              Activity
            </Link>
          )}
          <SettingsLink className={on("/settings")} />
        </nav>
        <SearchBar />
        <span className="account">
          <Link to="/settings/account">{user.display_name}</Link>
          <SignOut onDone={onChanged} />
        </span>
      </header>
      {line && (
        <p className="restart-line" role="status">
          {line}
        </p>
      )}
      <main>
        {path === "/settings" ? null : path.startsWith("/settings/") ? (
          <SettingsLayout path={path}>
            <Page path={path} mode={mode} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
          </SettingsLayout>
        ) : (
          <Page path={path} mode={mode} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
        )}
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
    <>
      <button type="button" onClick={run}>
        Sign out
      </button>
      {failed && (
        <>
          <span className="trouble">Failed</span>
          <Help text={failed} about="Sign out" />
        </>
      )}
    </>
  );
}

/** The Library, with how many things on its Unmatched tab wait for a person. */
function LibraryLink({ className }: { className?: string }) {
  const unmatched = useUnmatched();
  const words = unmatched.total ? unmatchedWords(unmatched).join(", ") : undefined;
  return (
    <Link to="/" className={className}>
      Library
      {words && (
        <span className="nav-count" title={words} aria-label={words}>
          {unmatched.total}
        </span>
      )}
    </Link>
  );
}

/** Settings, with how many things wait for a person there; it opens the first subpage that has one. */
function SettingsLink({ className }: { className?: string }) {
  const waiting = useWaiting();
  const count = waiting.reduce((sum, w) => sum + w.count, 0);
  const words = count > 0 ? waiting.flatMap((w) => w.words).join(", ") : undefined;
  const first = waiting[0]?.page;
  return (
    <Link to={first ? `/settings/${first}` : "/settings"} className={className}>
      Settings
      {words && (
        <span className="nav-count" title={words} aria-label={words}>
          {count}
        </span>
      )}
    </Link>
  );
}

/** The mode this process started in; the reload after a restart reads it again. */
function useMode(): Mode | undefined {
  const info = useLoad(
    "system_info",
    () => call<SystemInfoOutput>("system_info", {}),
    () => false,
  );
  return info.status === "ready" ? info.value.mode : undefined;
}

function Page(props: {
  path: string;
  mode: Mode | undefined;
  user: User;
  onChanged: () => void;
  onTitleTab: (lit: LitTab) => void;
}) {
  const { path, mode, user, onChanged, onTitleTab } = props;
  if (path === "/") return <Library />;
  if (path === ONBOARDING_PATH) return <Onboarding />;
  if (path === "/wants") return <Wants />;
  if (path === "/activity") return <Activity />;
  if (path === COMPARE_PATH) return !mode ? <Loading /> : showsCompare(mode) ? <Compare /> : <NotFound />;
  const settings = /^\/settings\/([a-z]+)$/.exec(path)?.[1];
  if (settings && isSettingsPage(settings)) return <SettingsSubpage page={settings} user={user} onChanged={onChanged} />;
  const warning = /^\/settings\/warnings\/(warning_[0-9A-Za-z]+)$/.exec(path);
  if (warning?.[1]) return <WarningPage key={warning[1]} warningId={warning[1]} />;
  const profile = /^\/settings\/profiles\/([^/]+)$/.exec(path)?.[1];
  if (profile) return <ProfilePage id={decodeURIComponent(profile)} />;
  const tracker = /^\/settings\/trackers\/([^/]+)$/.exec(path)?.[1];
  if (tracker) return <TrackerPage id={decodeURIComponent(tracker)} />;
  const title = /^\/titles\/(title_[0-9A-Za-z]+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={title[1]} onTab={onTitleTab} />;
  const want = /^\/wants\/(want_[0-9A-Za-z]+)$/.exec(path);
  if (want?.[1]) return <WantPage key={want[1]} wantId={want[1]} />;
  return <NotFound />;
}
