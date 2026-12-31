import { useCallback, useEffect, useState, type MouseEvent, type ReactNode } from "react";
import { SESSION_KEY, SIGNED_OUT, call } from "./api";
import { session } from "./auth";
import { ErrorBox, Loading, forgetLoaded, useLoad } from "./common";
import { NotFound } from "./not-found";
import { keepFor } from "./kept-for";
import { startLive, useRestartLine } from "./live";
import { Activity } from "./pages/Activity";
import { useCleanupWaiting } from "./pages/Cleanup";
import { Compare } from "./pages/Compare";
import { DOWNLOADS_PATH, Downloads } from "./pages/Downloads";
import { COMPARE_PATH, SWITCH_PATH } from "./compare";
import { addressedId, inShadow } from "./nav";
import { useMode } from "./use-mode";
import { Library } from "./pages/Library";
import { TrackerPage } from "./pages/TrackerPage";
import { AutomationPage } from "./pages/AutomationPage";
import { AUTOMATIONS_PATH } from "./automations";
import { ADAPTERS, AdapterPage } from "./pages/AdapterPage";
import { AdaptersAddress } from "./pages/Adapters";
import { AUTHORIZE_PAGE, ChooseName, Consent, SETUP_PAGE, SIGN_IN_PAGE, Setup, SignIn } from "./pages/SignIn";
import { TitlePage, type LitTab } from "./pages/TitlePage";
import { SwitchToActive, SwitchedToActive } from "./pages/SwitchToActive";
import { Wants } from "./pages/Wants";
import { FIRST_SETTINGS, SettingsLayout, SettingsSubpage, isSettingsPage } from "./pages/Settings";
import { WARNINGS_PATH, WarningPage, useOpenWarnings } from "./pages/Warnings";
import { Closed, Link, navigate, redirect, useLocation } from "./router";
import { SearchBar } from "./search";
import { SignOut } from "./sign-out";
import { ONBOARDING_PATH, closedBySetup } from "./onboarding";
import { Onboarding, loadOnboarding, onboardingChanged } from "./pages/Onboarding";
import type { Mode, AppearanceSettings, User, TitleReadOutput } from "./types";
import { Help } from "./help";
import { Blackout } from "./blackout";
import { LIBRARY_SEARCH_PATH } from "./library-search";
import { LibrarySearch } from "./pages/LibrarySearch";
import { Preview } from "./preview-dialog";
import { SHADOW, countOf } from "./words";
import { followPageName } from "./page-name";
import { HardErrors, useHardErrorsLoading } from "./hard-errors";
import { TaskBar } from "./task-bar";
import { paint } from "./theme";
import { useSettings } from "./pages/SettingsBlocks";

async function checkSession() {
  const state = await session();
  keepFor(state.user?.id, sessionStorage, forgetLoaded);
  return state;
}

/** Setup, sign-in or the display-name prompt until someone is signed in with a name. */
export function App() {
  const [version, setVersion] = useState(0);
  const recheck = () => setVersion((n) => n + 1);
  const loaded = useLoad(`session:${version}`, checkSession, false);
  useEffect(followPageName, []);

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
    if (location.pathname === SIGN_IN_PAGE) navigate("/");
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
  if (loaded.status === "failed") {
    return (
      <main>
        <ErrorBox error={loaded.error} />
      </main>
    );
  }
  const state = loaded.value;
  if (state.setup) return <Setup state={state} onDone={recheck} />;
  if (!state.user && !pageAt(movedTo(path) ?? path) && path !== SIGN_IN_PAGE && path !== AUTHORIZE_PAGE) {
    return (
      <main>
        <NotFound />
      </main>
    );
  }
  // By its address also for someone the provider signed in: only a password's Session may change the provider.
  const toPassword = path === SIGN_IN_PAGE && state.password_sign_in && state.signed_in_by !== "password";
  if (!state.user || toPassword) return <SignIn state={state} onDone={signedIn} />;
  if (!state.user.display_name) return <ChooseName user={state.user} onDone={recheck} />;
  if (path === AUTHORIZE_PAGE) return <Consent user={state.user} />;
  return (
    <>
      <Shell user={state.user} onChanged={recheck} />
      <Blackout />
    </>
  );
}

function Shell({ user, onChanged }: { user: User; onChanged: () => void }) {
  const { path } = useLocation();
  useEffect(startLive, []);
  useTheme();
  const line = useRestartLine();
  const onboarding = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const setup = onboarding.status === "ready" ? onboarding.value : undefined;
  const inSetup = !!setup?.unfinished;
  const closed = useCallback((to: string) => closedBySetup(setup, to), [inSetup]);
  const shut = closed(path);
  // Drawn before the redirect too, so Back to a closed page leaves the open step as it is.
  const drawn = shut ? ONBOARDING_PATH : path;
  useEffect(() => {
    if (shut) return redirect(ONBOARDING_PATH);
    const moved = movedTo(path);
    if (moved) redirect(moved + location.search);
  }, [path, shut]);
  const mode = useMode();
  const [titleTab, setTitleTab] = useState<LitTab>();
  const tab = titleTab !== undefined && path === `/titles/${titleTab.titleId}` ? titleTab.tab : undefined;
  const on = (prefix: string) => path === prefix || path.startsWith(`${prefix}/`);
  const warnings = useOpenWarnings();
  const errorsLoading = useHardErrorsLoading();
  // Neither the menu nor a page shows before it is known whether setup closes them, and which hard errors stand above it (rule 26).
  if (onboarding.status === "loading" || errorsLoading) return <Loading />;
  return (
    <Closed.Provider value={closed}>
      <SkipLink />
      <header className="site-header">
        <Link to="/" className="brand">
          <img src="/bowerbird-icon.svg" alt="" width="40" height="40" />
          Bowerbird
        </Link>
        {mode && inShadow(mode) && (
          <span className="pill site-mode">
            {inSetup ? SHADOW : <Link to={COMPARE_PATH}>{SHADOW}</Link>} <Help tip="server.mode" about={SHADOW} />
          </span>
        )}
        {!inSetup && (
          <>
            <nav>
              <Link to="/" current={path === "/" || tab === "library"}>
                <span className="nav-word">Library</span>
              </Link>
              <Link to="/wants" current={tab === "wants" || on("/wants")}>
                <span className="nav-word">Wants</span>
              </Link>
              <Link to={DOWNLOADS_PATH} current={on(DOWNLOADS_PATH)}>
                <span className="nav-word">Downloads</span>
              </Link>
              {mode &&
                (inShadow(mode) ? (
                  <Link to={COMPARE_PATH} current={on(COMPARE_PATH)}>
                    <span className="nav-word">Compare</span>
                  </Link>
                ) : (
                  <ActivityLink current={on("/activity")} />
                ))}
              <SettingsLink open={warnings} current={on("/settings")} />
            </nav>
            <SearchBar />
          </>
        )}
        <span className="account">
          {!inSetup && (
            <Link to="/settings/account" title={user.display_name ?? undefined}>
              {user.display_name}
            </Link>
          )}
          <SignOut onDone={onChanged} />
        </span>
      </header>
      <TaskBar />
      {line && (
        <p className="restart-line" role="status">
          {line}
        </p>
      )}
      <main id="main" tabIndex={-1}>
        <HardErrors inSetup={inSetup} />
        {drawn === "/settings" ? null : drawn.startsWith("/settings/") ? (
          <SettingsLayout path={drawn}>
            <Page path={drawn} mode={mode} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
          </SettingsLayout>
        ) : (
          <Page path={drawn} mode={mode} user={user} onChanged={onChanged} onTitleTab={setTitleTab} />
        )}
      </main>
      <Preview />
    </Closed.Provider>
  );
}

/** Past the header to the page. Not a `#main` address: the router would take it as leaving. */
function SkipLink() {
  const skip = (event: MouseEvent) => {
    event.preventDefault();
    document.getElementById("main")?.focus();
  };
  return (
    <a href="#main" className="button skip-link" onClick={skip}>
      Skip to content
    </a>
  );
}

/** Opens Warnings while one is open and not dismissed, else the first Settings page; the badge counts them. */
function SettingsLink({ open, current }: { open: number; current: boolean }) {
  return (
    <Link to={open > 0 ? WARNINGS_PATH : FIRST_SETTINGS} current={current}>
      <span className="nav-word">Settings</span>
      <NavCount count={open} words={countOf(open, "open warning")} />
    </Link>
  );
}

/** The badge counts the Titles with a mark for cleanup nobody approved. */
function ActivityLink({ current }: { current: boolean }) {
  const waiting = useCleanupWaiting();
  return (
    <Link to="/activity" current={current}>
      <span className="nav-word">Activity</span>
      <NavCount count={waiting} words={`${countOf(waiting, "film or show", "films and shows")} with a deletion waiting for approval`} />
    </Link>
  );
}

function NavCount({ count, words }: { count: number; words: string }) {
  if (count === 0) return null;
  return (
    <span className="nav-count alert" title={words} aria-label={words}>
      {count}
    </span>
  );
}

/** Repaints on every save of `appearance.theme`, in every open tab. */
function useTheme() {
  const settings = useSettings();
  const name = settings.status === "ready" ? (settings.value.values.appearance as Partial<AppearanceSettings> | undefined)?.theme : undefined;
  useEffect(() => {
    if (name) paint(name);
  }, [name]);
}

/** Where an address that is no page of its own leads. */
function movedTo(path: string): string | undefined {
  if (path === "/settings") return FIRST_SETTINGS;
  // Warnings lived at /warnings before they moved under Settings.
  const old = /^\/warnings(\/.*)?$/.exec(path);
  return old ? WARNINGS_PATH + (old[1] ?? "") : undefined;
}

type PageProps = {
  path: string;
  mode: Mode | undefined;
  user: User;
  onChanged: () => void;
  onTitleTab: (lit: LitTab) => void;
};

/** The page at `path`; the component library draws the Settings ones too. */
export function Page(props: PageProps) {
  return pageAt(props.path)?.(props) ?? <NotFound />;
}

/** What draws the page at `path`; nothing for an address that leads nowhere. */
function pageAt(path: string): ((props: PageProps) => ReactNode) | undefined {
  if (path === "/") return () => <Library />;
  if (path === ONBOARDING_PATH) return ({ mode }) => <Onboarding mode={mode} />;
  if (path === "/wants") return () => <Wants />;
  if (path === DOWNLOADS_PATH) return () => <Downloads />;
  if (path === "/activity") return () => <Activity />;
  if (path === COMPARE_PATH) return ({ mode }) => (!mode ? <Loading /> : inShadow(mode) ? <Compare /> : <NotFound />);
  if (path === SWITCH_PATH) return ({ mode }) => (!mode ? <Loading /> : inShadow(mode) ? <SwitchToActive /> : <SwitchedToActive />);
  if (path === ADAPTERS) return () => <AdaptersAddress />;
  if (path === LIBRARY_SEARCH_PATH) return () => <LibrarySearch />;
  const settings = /^\/settings\/([a-z]+)$/.exec(path)?.[1];
  if (settings && isSettingsPage(settings)) return ({ user, onChanged }) => <SettingsSubpage page={settings} user={user} onChanged={onChanged} />;
  const warning = itemId(path, WARNINGS_PATH, "warning");
  if (warning) return () => <WarningPage key={warning} warningId={warning} />;
  const adapter = addressedId(path, "/settings/adapters");
  if (adapter) return () => <AdapterPage id={adapter} />;
  const tracker = addressedId(path, "/settings/trackers");
  if (tracker) return () => <TrackerPage id={tracker} />;
  const automation = addressedId(path, AUTOMATIONS_PATH);
  if (automation) return () => <AutomationPage key={automation} id={automation} />;
  const title = itemId(path, "/titles", "title");
  if (title) return ({ onTitleTab }) => <TitlePage key={title} titleId={title} onTab={onTitleTab} />;
  const want = itemId(path, "/wants", "want");
  if (want) return () => <WantAddress key={want} wantId={want} />;
  return undefined;
}

/** A Want has no page of its own: its address opens its Title's. */
function WantAddress({ wantId }: { wantId: string }) {
  const { query } = useLocation();
  const loaded = useLoad(`title_read:want:${wantId}`, () => call<TitleReadOutput>("title_read", { want_id: wantId, seasons: [] }), false);
  const title = loaded.status === "ready" ? loaded.value.title.id : undefined;
  useEffect(() => {
    if (title) redirect(`/titles/${title}${query.size > 0 ? `?${query}` : ""}`);
  }, [title]);
  if (loaded.status !== "failed") return <Loading />;
  return loaded.error.kind === "not_found" ? <NotFound /> : <ErrorBox error={loaded.error} />;
}

/** The id after `base`, shaped as the server makes them (`BODY_LENGTH` in `id.rs`): any other shape names nothing, so it is never asked for. */
function itemId(path: string, base: string, entity: string): string | undefined {
  return new RegExp(`^${base}/(${entity}_[0-9A-Za-z]{17})$`).exec(path)?.[1];
}
