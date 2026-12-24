import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { call } from "../api";
import { PageHead } from "../page-head";
import { ErrorBox, Loading, type Loaded, useAction, useLoad, useMediaPaths } from "../common";
import type { LiveMessage } from "../live";
import { DraftProvider, SecretNamesUnder, useDraft } from "../fields";
import { SubmitButton } from "../form-hold";
import { Refusals } from "../form";
import { hardlinkRefusals, hardlinksSettled } from "../hardlink-check";
import { IMPORTABLE } from "../import-rows";
import { ImportScreen, importChanged } from "../import-screen";
import { ARR_STEP_PATH, ASKED, STEPS, awaitSaved, heldByImport, importDone, importWaits, isPast, nextStep, stepAt, stepMark, stepPath, type Step } from "../onboarding";
import { enterStays } from "../modal";
import { navigate, redirect, useCarried, useLocation } from "../router";
import { say, sayDone } from "../notice";
import { NO_ARR, allScanned, carriesArr, type Arr } from "../setup-arr";
import { ButtonPrimary } from "../button";
import { Named, useNames, useTrackerList } from "../tracker-names";
import { at } from "../tree";
import type { ClientState, DownloadListOutput, ImportGetOutput, LibraryUnmatchedOutput, Mode, OnboardingGetOutput, OnboardingSkipOutput, OnboardingStep } from "../types";
import { HintScope } from "../help";
import { CLIENT_STATE_WORDS, DOWNLOAD_CLIENT_NAME, FOLDERS_TO_CONFIRM, SKIPPED_LABEL, countOf, trackerOn, trackerState } from "../words";
import { ARR_SOURCES, ArrStep, importRunChanged, loadImport } from "./ArrStep";
import { ClientHeadOf, useClientState } from "./Downloads";
import { HardlinkChecks, useHardlinks } from "./HardlinkChecks";
import { MediaPathsStep } from "./MediaPathsStep";
import { MissingStep } from "./MissingStep";
import { ProfilesStep } from "./ProfilesStep";
import { RemoveItem, SettingValues, useSettings } from "./SettingsBlocks";
import { useKeyColumn } from "../key-column";
import { SetupSteps, type SetupStep } from "../setup-steps";
import { TableRow } from "../table-row";
import { BinButton } from "../bin";
import { PICKED_PROWLARR, PROWLARR, throughProwlarr } from "../prowlarr";
import { NewSite, TrackerTest } from "./TrackerPage";
import { StateWord, switchedOn, useConfigList, useFeeds } from "./Trackers";

export const onboardingChanged = (change: LiveMessage) =>
  change.kind === "event" && ["config_applied", "onboarding_skipped"].includes(change.event.name);

export const loadOnboarding = () => call<OnboardingGetOutput>("onboarding_get");

/** Where a step's setting is set later: its Skip's Notice links there. */
const SET_LATER: Partial<Record<Step, string>> = {
  tracker: "/settings/trackers",
  arr: ARR_STEP_PATH,
  client: "/settings/downloads",
};

/** A step's Skip; `left` is what stays as it is, as the step shows it. */
type SkipButton = (left?: string) => ReactNode;

export function Onboarding({ mode }: { mode?: Mode }) {
  const { query } = useLocation();
  const state = useLoad("onboarding_get", loadOnboarding, onboardingChanged);
  const shown = useClientState();
  const client = shown?.client;
  // Kept while the steps between are open: the Media paths step takes them.
  const [arr, setArr] = useState<Arr>(NO_ARR);
  const ended = state.status === "ready" && !state.value.unfinished;
  // Gone on from here, before the read that says so.
  const [left, setLeft] = useState<ReadonlySet<Step>>(new Set());
  const passed: ReadonlySet<Step> = new Set([...left, ...(state.status === "ready" ? state.value.passed : [])]);
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const { done, read: known } = useStepsDone(state, imported, client, arr, passed);
  useCarried(carriesArr(arr, !!done.paths));
  const step = stepAt(query, done, passed, ended);
  const title = STEPS.find((one) => one.step === step)?.title ?? "";
  // Named in the address, so a setting read or saved while the step is open never moves the page to another.
  const named = query.get("step") === step;
  // Until every answer is read, the first step still to do is not known.
  const opens = named || known;
  useEffect(() => {
    if (opens && !named) redirect(stepPath(step));
  }, [opens, named, step]);
  const go = (next: Step) => navigate(stepPath(next));
  const leaving = useAction();
  /** Records the step as gone on from, then opens `next`, or after the last asked step the first one still to do. */
  const pass = (next?: Step, then?: () => void) =>
    void leaving.run(
      async () => {
        if (!ended && !passed.has(step)) await call<OnboardingSkipOutput>("onboarding_skip", { step });
      },
      () => {
        const now = new Set(passed).add(step);
        setLeft(now);
        then?.();
        go(next ?? nextStep(done, now));
      },
    );
  const [finished, setFinished] = useState<ReadonlySet<Step>>(new Set());
  const saved = (next?: Step) => {
    setFinished((now) => new Set(now).add(step));
    pass(next);
  };
  const hardlinks = useHardlinks();
  // Opened again past a client that answers, its check runs by itself.
  const checking = step === "client" && client === "ready" && !hardlinks.asked;
  useEffect(() => {
    if (checking) void hardlinks.run().catch(() => undefined);
  }, [checking]);
  /** A client that does not answer holds up nothing; one that does is asked for a file to hard link, and stays while that is refused or not known. */
  const clientSaved = async () => {
    const { client: now } = await call<DownloadListOutput>("download_list", { limit: 1 }).catch(() => ({ client: undefined }));
    if (now === "ready") {
      const found = await hardlinks.run().catch(() => undefined);
      if (found && !hardlinksSettled(found.checks)) return;
    }
    saved("tracker");
  };
  // Once read as done it answers for itself: a Tracker removed later reads Skipped.
  const read = ASKED.filter((one) => finished.has(one) && done[one]);
  if (read.length > 0) setFinished(new Set([...finished].filter((one) => !read.some((of) => of === one))));
  const skip: SkipButton = (answer) => (
    <button
      type="button"
      disabled={leaving.pending}
      onClick={() => pass(STEPS[STEPS.findIndex((one) => one.step === step) + 1]?.step, () => say({ word: SKIPPED_LABEL, name: title, to: SET_LATER[step], answer }))}
    >
      Skip
    </button>
  );
  if (!opens) return <Loading />;
  const open = ended || nextStep(done, passed) === "complete";
  const steps = STEPS.map(({ step: one, title: name }): SetupStep => {
    const to = stepPath(one);
    if (one === "complete") return { title: name, to, closed: !open };
    const failed =
      one === "client" && client && client !== "ready" && client !== "off" ? CLIENT_STATE_WORDS[client] : one === "paths" && imported.status === "ready" && importWaits(imported.value) ? FOLDERS_TO_CONFIRM : undefined;
    const past = isPast(one, step, passed) || (state.status === "ready" && state.value.skipped);
    return { title: name, to, mark: failed ? "failed" : stepMark(awaitSaved(done[one], finished.has(one)), past), word: failed };
  });
  const body = (
    <>
      <SetupSteps steps={steps} current={stepPath(step)} />
      {step === "client" ? <ClientHeadOf title={title} shown={shown} /> : <PageHead title={title} />}
      {step === "arr" && <ArrStep mode={mode} arr={arr} onArr={setArr} onNext={() => saved("profiles")} skip={skip()} />}
      {step === "profiles" && <ProfilesStep onNext={() => saved("paths")} />}
      {step === "paths" && <MediaPathsStep arr={arr} onArr={setArr} onNext={() => saved("import")} />}
      {step === "import" && <ImportScreen onDone={() => saved("missing")} />}
      {step === "missing" && <MissingStep onNext={() => saved("client")} onStep={go} />}
      {step === "client" && <ClientFields onNext={() => pass("tracker")} skip={skip()} ready={client === "ready"} hardlinks={hardlinks} />}
      {step === "tracker" && <TrackerStep onNext={() => saved()} skip={skip} />}
      {step === "complete" && <CompleteStep ended={ended} />}
      {leaving.error && <ErrorBox error={leaving.error} />}
    </>
  );
  return (
    <section className="onboarding">
      {step === "client" ? (
        // One Draft for the fields and the head's Test.
        <DraftProvider onSaved={() => void clientSaved()}>{body}</DraftProvider>
      ) : (
        body
      )}
    </section>
  );
}

/** The one way to end setup, which opens the other pages. */
function CompleteStep({ ended }: { ended: boolean }) {
  const finish = useAction();
  const [finishing, setFinishing] = useState(false);
  // Home only once `onboarding_get` reads it ended: before that every page but setup is closed.
  useEffect(() => {
    if (finishing && ended) navigate("/");
  }, [finishing, ended]);
  return (
    <>
      <p className="actions">
        <ButtonPrimary disabled={finish.pending || finishing} onClick={() => void finish.run(() => call<OnboardingSkipOutput>("onboarding_skip"), () => setFinishing(true))}>
          Finish setup
        </ButtonPrimary>
      </p>
      {finish.error && <ErrorBox error={finish.error} />}
    </>
  );
}

/** Each step's setting, read from the operation that serves it; undefined until it is read. `read` once all are, the client aside, which may be slow to answer. */
function useStepsDone(state: Loaded<OnboardingGetOutput>, imported: Loaded<ImportGetOutput>, client: ClientState | undefined, arr: Arr, passed: ReadonlySet<Step>): { done: Record<OnboardingStep, boolean | undefined>; read: boolean } {
  const settings = useSettings();
  const media = useMediaPaths();
  const waiting = useLoad("library_unmatched:waiting", () => call<LibraryUnmatchedOutput>("library_unmatched", { reasons: [...IMPORTABLE], limit: 1 }), importChanged);
  const from = <T,>(loaded: Loaded<T>, holds: (value: T) => boolean | undefined) => (loaded.status === "ready" ? holds(loaded.value) : undefined);
  const paths = from(state, (onboarding) => onboarding.media_paths > 0);
  // Nothing waits once every scan succeeded: Done without a visit.
  const nothingLeft = from(media, ({ media_paths }) => (allScanned(media_paths) ? from(waiting, ({ total }) => total === 0) : false));
  const held = imported.status === "ready" ? heldByImport(imported.value, paths, nothingLeft) : { paths };
  const done = {
    paths: held.paths,
    // An older install, or one whose Profiles were all edited, has nothing to answer.
    profiles: from(state, (onboarding) => onboarding.profiles_answered || onboarding.profiles.length === 0),
    tracker: from(state, (onboarding) => onboarding.trackers > 0),
    // Read by Check, it is brought in once the Media paths are saved.
    arr: arr.found ? true : from(imported, (run) => from(settings, ({ values }) => importDone(run, ARR_SOURCES.some(({ source }) => !!at(values, `compare.${source}.url`))))),
    import: held.import,
    // It asks for nothing, so seen is done.
    missing: passed.has("missing") || from(state, () => false),
    client: client === undefined ? undefined : client === "ready",
  };
  return { done, read: [state, imported, settings, media, waiting].every(({ status }) => status !== "loading") };
}

/** Each Tracker saved, with its state, then Settings > Trackers' Site form to add one more. */
function TrackerStep({ onNext, skip }: { onNext: () => void; skip: SkipButton }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const feeds = useFeeds();
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const names = useNames();
  return (
    <>
      {saved.length > 0 && (
        <table>
          <thead>
            <TableRow rowStyle="head">
              <th>Name</th>
              <th>State</th>
              <th />
            </TableRow>
          </thead>
          <tbody>
            {saved.map((file) => {
              const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === file.id) : undefined;
              const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === file.id) : undefined;
              const on = switchedOn(file.item);
              const name = names.tracker(file.id);
              return (
                <TableRow rowStyle="plain" key={file.id}>
                  <td className="row-name">
                    <Named id={file.id} name={name} />
                  </td>
                  <td>
                    <StateWord file={file} listed={tracker} feed={feed} />
                  </td>
                  <td className="row-actions">
                    <TrackerTest id={file.id} name={name} disabled={!trackerOn(trackerState(tracker, feed, on))} />{" "}
                    {throughProwlarr(file.item) ? <BinButton what={`Tracker ${name}`} onDelete={() => undefined} disabled /> : <RemoveItem kind="tracker" id={file.id} name={name} />}
                  </td>
                </TableRow>
              );
            })}
          </tbody>
        </table>
      )}
      {/* Next is the one way to add: the saved form goes on from `onSaved`. */}
      <DraftProvider onSaved={onNext}>
        <TrackerAdd nameOf={names.adapter} onNext={onNext} saved={saved.length} skip={skip(countOf(saved.length, "Tracker"))} />
      </DraftProvider>
    </>
  );
}

/** Next adds the Tracker filled in, then goes on; with none picked it goes on only past a saved Tracker, and Skip is the way past none. */
function TrackerAdd(props: { nameOf: (id: string) => string; onNext: () => void; saved: number; skip: ReactNode }) {
  const { nameOf, onNext, saved, skip } = props;
  const draft = useDraft();
  const [picked, setPicked] = useState<string>();
  const form = useRef<HTMLFormElement>(null);
  useKeyColumn(form);
  const next = () => {
    if (picked === undefined) return onNext();
    const item = draft.items[`tracker/${picked}`]?.item;
    const name = picked === PICKED_PROWLARR ? PROWLARR : String(at(item, "name") ?? nameOf(String(at(item, "adapter"))));
    void sayDone("Add", draft.save().then((worked) => worked && { name }));
  };
  return (
    <>
      <form
        ref={form}
        className="sign-in-form"
        noValidate
        onKeyDown={enterStays}
        onSubmit={(event) => event.preventDefault()}
      >
        <SecretNamesUnder value={`tracker.${picked ?? ""}.`}>
          <HintScope value="tracker.">
            <NewSite picked={picked} onPick={setPicked} />
          </HintScope>
        </SecretNamesUnder>
        {picked !== undefined && <Refusals />}
      </form>
      <p className="actions">
        <SubmitButton disabled={draft.saving || (picked === undefined ? saved === 0 : draft.changes === 0)} onClick={next}>
          Next
        </SubmitButton>
        {skip}
      </p>
    </>
  );
}

const SAVE_PATH = "qbittorrent.save_path";

/** Settings > Downloads' address and sign-in fields; the head's Test is that page's too. Next is the only Save. */
function ClientFields(props: { onNext: () => void; skip: ReactNode; ready: boolean; hardlinks: ReturnType<typeof useHardlinks> }) {
  const { onNext, skip, hardlinks } = props;
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  // The fields are Settings > Downloads' own, drawn once settings load.
  const drawn = useSettings().status === "ready";
  useEffect(() => {
    if (drawn) form.current?.querySelector("input")?.focus();
  }, [drawn]);
  // Drawn once refused, and kept while it is answered: with none set, qBittorrent's own may be in a Media path.
  const refused = draft.errors.some((error) => error.field === SAVE_PATH);
  const [asksFolder, setAsksFolder] = useState(false);
  if (refused && !asksFolder) setAsksFolder(true);
  const linkRefused = props.ready && hardlinks.found !== undefined && hardlinkRefusals(hardlinks.found.checks).length > 0;
  // An edited address or sign-in is saved and checked by Next, so a refusal does not hold it.
  const edited = draft.changes > 0;
  const held = hardlinks.running || (linkRefused && !edited);
  const next = (event: FormEvent) => {
    event.preventDefault();
    if (held) return;
    if (draft.changes === 0) return onNext();
    void sayDone("Save", draft.save().then((worked) => worked && { name: DOWNLOAD_CLIENT_NAME }));
  };
  return (
    <form noValidate onKeyDown={enterStays} onSubmit={next} ref={form}>
      <SettingValues page="downloads" only={["qbittorrent.url", "qbittorrent.username", "qbittorrent.password", ...(asksFolder ? [SAVE_PATH] : [])]} />
      <Refusals />
      <p className="actions">
        <SubmitButton disabled={draft.saving || held}>Next</SubmitButton>
        {skip}
      </p>
      {/* Under the buttons, so an answer moves none of them. */}
      {props.ready && <HardlinkChecks hardlinks={hardlinks} edited={edited} />}
    </form>
  );
}
