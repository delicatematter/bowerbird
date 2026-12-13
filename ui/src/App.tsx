import { useEffect, useId, useState } from "react";
import { SESSION_KEY, SIGNED_OUT } from "./api";
import { session, signOut, type SessionState } from "./auth";
import { Empty, ErrorBox, Loading, forgetLoaded, toOperationError, useLoad } from "./common";
import { startLive, useLiveDown } from "./live";
import { Activity } from "./pages/Activity";
import { Library } from "./pages/Library";
import { useOnDiskWaiting } from "./pages/OnDisk";
import { AUTHORIZE_PAGE, ChooseName, Consent, SETUP_PAGE, Setup, SignIn } from "./pages/SignIn";
import { TitlePage, type LitTab } from "./pages/TitlePage";
import { WantPage } from "./pages/WantPage";
import { Wants } from "./pages/Wants";
import { MOVED, RENAMED, SettingsLayout, SettingsSubpage, isSettingsPage } from "./pages/Settings";
import { WarningPage } from "./pages/Warnings";
import { Link, navigate, redirect, useLocation } from "./router";
import { SearchBar, focusSearch } from "./search";
import { ONBOARDING_PATH, Onboarding, loadOnboarding, onboardingChanged } from "./pages/Onboarding";
import type { User } from "./types";
import { Tooltip } from "./tooltip";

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
  const down = useLiveDown();
  const moved = movedTo(path);
  const onboarding = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const unfinished = onboarding.status === "ready" && onboarding.value.unfinished;
  useEffect(() => {
    if (unfinished && path === "/") redirect(ONBOARDING_PATH);
  }, [unfinished, path]);
  useEffect(() => {
    if (moved === undefined) return;
    redirect(moved + location.search);
    if (path === "/add") focusSearch();
  }, [moved]);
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
          <Link to="/" className={path === "/" || tab === "library" ? "on" : undefined}>
            Library
          </Link>
          <Link to="/wants" className={tab === "wants" ? "on" : on("/wants")}>
            Wants
          </Link>
          <Link to="/activity" className={on("/activity")}>
            Activity
          </Link>
          <SettingsLink className={on("/settings")} />
        </nav>
        <SearchBar />
        <span className="account">
          <Link to="/settings/account">{user.display_name}</Link>
          <SignOut onDone={onChanged} />
        </span>
      </header>
      {down && (
        <p className="live-down" role="status">
          Reconnecting…
        </p>
      )}
      <main>
        {moved !== undefined ? null : path.startsWith("/settings/") ? (
          <SettingsLayout path={path}>
            <Page path={path} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
          </SettingsLayout>
        ) : (
          <Page path={path} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
        )}
      </main>
    </>
  );
}

/** Where an old address lives now: under Settings, or for Add the search bar. */
function movedTo(path: string): string | undefined {
  if (path === "/add") return "/";
  if (RENAMED[path] !== undefined) return RENAMED[path];
  const top = `/${path.split("/")[1] ?? ""}`;
  const to = MOVED[top];
  return to === undefined ? undefined : to + path.slice(top.length);
}

function SignOut({ onDone }: { onDone: () => void }) {
  const [failed, setFailed] = useState<string>();
  const tip = useId();
  const run = () =>
    signOut().then(
      () => {
        forgetLoaded();
        navigate("/");
        onDone();
      },
      (e: unknown) => setFailed(toOperationError(e).message),
    );
  // Always wrapped: the click that fails has opened the tip, so the error shows when it lands.
  return (
    <Tooltip text={failed} id={tip}>
      <button type="button" onClick={run} aria-describedby={failed ? tip : undefined}>
        Sign out
      </button>
    </Tooltip>
  );
}

/** Settings, with how many files on disk wait for a person; the tip says which. */
function SettingsLink({ className }: { className?: string }) {
  const { files, picks, notFound } = useOnDiskWaiting();
  const count = files + picks + notFound;
  const words =
    count > 0
      ? "On disk: " +
        [files > 0 && `${files} unrecognised`, picks > 0 && `${picks} to pick`, notFound > 0 && `${notFound} not found`]
          .filter(Boolean)
          .join(", ")
      : undefined;
  return (
    <Tooltip text={words}>
      <Link to="/settings" className={className}>
        Settings
        {words && (
          <span className="nav-count" aria-label={words}>
            {count}
          </span>
        )}
      </Link>
    </Tooltip>
  );
}

function Page(props: {
  path: string;
  user: User;
  onChanged: () => void;
  onTitleTab: (lit: LitTab) => void;
}) {
  const { path, user, onChanged, onTitleTab } = props;
  if (path === "/") return <Library />;
  if (path === ONBOARDING_PATH) return <Onboarding />;
  if (path === "/wants") return <Wants />;
  if (path === "/activity") return <Activity />;
  const settings = /^\/settings\/([a-z]+)$/.exec(path)?.[1];
  if (settings && isSettingsPage(settings)) return <SettingsSubpage page={settings} user={user} onChanged={onChanged} />;
  const warning = /^\/settings\/warnings\/(warning_[0-9A-Za-z]+)$/.exec(path);
  if (warning?.[1]) return <WarningPage key={warning[1]} warningId={warning[1]} />;
  const title = /^\/titles\/(title_[0-9A-Za-z]+)$/.exec(path);
  if (title?.[1]) return <TitlePage key={title[1]} titleId={title[1]} onTab={onTitleTab} />;
  const want = /^\/wants\/(want_[0-9A-Za-z]+)$/.exec(path);
  if (want?.[1]) return <WantPage key={want[1]} wantId={want[1]} />;
  return (
    <Empty title="No page here">
      <Link to="/">Back to the library</Link>
    </Empty>
  );
}
