// A Tracker's own page, `/settings/trackers/<id>`, and the add page at `/settings/trackers/new` (#1217).
import { useState, type ReactNode } from "react";
import { call } from "../api";
import { ErrorBox, Loading, NotFound, useAction, useLoad } from "../common";
import { Confirm, useConfirm } from "../confirm";
import { DraftProvider, FieldEditor, SecretNamesUnder, useDraft } from "../fields";
import { DraftPage } from "../form";
import { redirect } from "../router";
import { newTracker, offeredScripts } from "../tracker-add";
import SECTIONS from "../tracker-sections.json";
import { at } from "../tree";
import type { ConfigSchemaOutput, ListedScript, RateLimit, SignInHold } from "../types";
import { HOLD_WHY_WORDS, SCRIPT_ORIGIN_WORDS, scriptSavedWords, shortTimeLabel } from "../words";
import { ItemErrors, saveItems, useItemAccess } from "./SettingsBlocks";
import { NEW_TRACKER, StateWord, trackerName, trackerPage, useConfigList, useFeeds, useTrackerList } from "./Trackers";

type Section = keyof typeof SECTIONS;

const TITLES: Record<Section, string> = {
  site: "Site",
  script: "Script",
  rate_limit: "Rate limit",
  // #1230: the Seeding section's own controls replace its Field's editor.
  seeding: "Seeding",
  searching: "Searching",
};

/** Two columns on a wide window; one, in `order`, on a narrow one (style.css). */
const COLUMNS: Section[][] = [
  ["site", "script", "rate_limit"],
  ["seeding", "searching"],
];

export function TrackerPage({ id }: { id: string }) {
  // The add page's Tracker takes its script's id once a site is picked. Kept across the redirect after its first
  // save: until config_list re-reads, the new Tracker's page loads instead of reading No page here.
  const [picked, setPicked] = useState<string>();
  return (
    <DraftProvider key={id} onSaved={() => id === NEW_TRACKER && picked && redirect(trackerPage(picked))}>
      <TrackerForm id={id} picked={picked} setPicked={setPicked} />
    </DraftProvider>
  );
}

function TrackerForm({ id: address, picked, setPicked }: { id: string; picked?: string; setPicked: (script: string) => void }) {
  const listed = useTrackerList();
  const configured = useConfigList("tracker");
  const schema = useLoad("config_schema", () => call<ConfigSchemaOutput>("config_schema", {}), false);
  const feeds = useFeeds();
  const draft = useDraft();
  const adding = address === NEW_TRACKER;
  const id = adding ? (picked ?? "") : address;
  const saved = configured.status === "ready" ? (configured.value.kinds[0]?.items ?? []) : [];
  const file = adding ? undefined : saved.find((item) => item.id === id);
  const scripts = listed.status === "ready" ? listed.value.scripts : [];
  const tracker = listed.status === "ready" ? listed.value.trackers.find((t) => t.id === id) : undefined;
  const { access, item, errors } = useItemAccess({
    kind: "tracker",
    id,
    file,
    inForce: (item, field) => {
      if (field.key !== "rate_limit") return undefined;
      const limit = tracker?.rate_limit ?? scripts.find((script) => script.id === at(item, "script"))?.rate_limit;
      return limit && rateLimitWords(limit);
    },
  });
  const failed = [listed, configured, schema].find((load) => load.status === "failed");
  if (failed?.status === "failed") return <ErrorBox error={failed.error} />;
  if (listed.status !== "ready" || configured.status !== "ready" || schema.status !== "ready") return <Loading />;
  if (!adding && !file) return id === picked ? <Loading /> : <NotFound />;
  const fields = schema.value.fields.tracker ?? [];
  const fieldsOf = (section: Section) =>
    (SECTIONS[section] as string[]).flatMap((key) => fields.find((field) => field.key === key) ?? []);
  const script = scripts.find((s) => s.id === at(item, "script"));
  const feed = feeds.status === "ready" ? feeds.value.feeds.find((f) => f.indexer_id === id) : undefined;
  const pick = (next: ListedScript) => {
    if (picked) draft.setItem("tracker", picked, null, null);
    draft.setItem("tracker", next.id, newTracker(next), undefined);
    setPicked(next.id);
  };
  const extra: Partial<Record<Section, ReactNode>> = {
    site: tracker?.sign_in_hold && <Held id={id} hold={tracker.sign_in_hold} />,
    script: script && <ScriptOrigin script={script} />,
    rate_limit: tracker?.quota && (
      <div className="field" data-key="today">
        <span className="field-key">today</span>
        <div className="field-value">
          {tracker.quota.used} used{tracker.quota.reserved > 0 && ` · ${tracker.quota.reserved} reserved`} · {tracker.quota.left} left
        </div>
      </div>
    ),
  };
  const ready = id !== "" && draft.changes > 0;
  const side = (
    <span className="tracker-state">
      {!adding && <StateWord listed={tracker} feed={feed} />}
      {tracker?.refused_until && <span>until {shortTimeLabel(tracker.refused_until, Date.now())}</span>}
      <button type="submit" className="primary" disabled={!ready || draft.saving}>
        Save
      </button>
    </span>
  );
  return (
    <DraftPage title={id ? trackerName(id, item, scripts) : "Add Tracker"} side={side} back={{ to: "/settings/trackers", label: "Trackers" }} submit="Save" ready={ready}>
      <ItemErrors file={file} errors={errors} fields={fields} />
      <SecretNamesUnder value={`tracker.${id}.`}>
        <div className="tracker-sections">
          {COLUMNS.map((column) => (
            <div key={column[0]} className="tracker-column">
              {column.map((section) =>
                section === "site" && adding ? (
                  <Panel key={section} section={section}>
                    <SitePick scripts={offeredScripts(scripts, saved)} picked={picked} onPick={pick} />
                    {picked && fieldsOf(section).map((field) => <FieldEditor key={field.key} field={field} access={access} />)}
                  </Panel>
                ) : (
                  id !== "" && (
                    <Panel key={section} section={section}>
                      {fieldsOf(section).map((field) => (
                        <FieldEditor key={field.key} field={field} access={access} />
                      ))}
                      {extra[section]}
                    </Panel>
                  )
                ),
              )}
            </div>
          ))}
        </div>
      </SecretNamesUnder>
      {!adding && <Delete id={id} />}
    </DraftPage>
  );
}

function Panel({ section, children }: { section: Section; children: ReactNode }) {
  return (
    <div className="panel tracker-section" data-section={section}>
      <h2>{TITLES[section]}</h2>
      {children}
    </div>
  );
}

/** The add page's first field: a named script no Tracker uses yet. */
function SitePick({ scripts, picked, onPick }: { scripts: ListedScript[]; picked?: string; onPick: (script: ListedScript) => void }) {
  return (
    <div className="tracker-site-pick">
      <select
          aria-label="Site"
          autoFocus
          value={picked ?? ""}
          onChange={(event) => {
            const script = scripts.find((s) => s.id === event.target.value);
            if (script) onPick(script);
          }}
        >
          <option value="" disabled>
            {scripts.length === 0 ? "Every site added" : "Pick a site"}
          </option>
          {scripts.map((script) => (
            <option key={script.id} value={script.id}>
              {script.name}
            </option>
          ))}
      </select>
    </div>
  );
}

/** The script's origin, and who saved it when. */
function ScriptOrigin({ script }: { script: ListedScript }) {
  const saved = scriptSavedWords(script, Date.now());
  return (
    <p className="tracker-script-origin">
      <span className="pill">{SCRIPT_ORIGIN_WORDS[script.origin]}</span>
      {saved && <span className="muted">{saved}</span>}
    </p>
  );
}

function rateLimitWords(limit: RateLimit): string {
  const words = [`${limit.per_minute} per minute`, `burst ${limit.burst}`];
  if (limit.per_day != null) words.push(`${limit.per_day} per day`);
  return words.join(" · ");
}

/** Clearing a Sign-in hold: the next poll or search signs in once. */
function Held({ id, hold }: { id: string; hold: SignInHold }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <div className="field" data-key="sign_in_hold">
      <span className="field-key">Sign-in hold</span>
      <div className="field-value">
        <span>
          {HOLD_WHY_WORDS[hold.why]} · {shortTimeLabel(hold.since, Date.now())}
        </span>
        {confirm.asking ? (
          <Confirm as="span" back="Keep held" busy={action.pending} onBack={confirm.back}>
            Clear hold?{" "}
            <button
              type="button"
              className="danger"
              disabled={action.pending}
              onClick={() => action.run(() => call("sign_in_hold_clear", { indexer_id: id }), confirm.done)}
            >
              Clear hold
            </button>
          </Confirm>
        ) : (
          <button ref={confirm.opener} type="button" aria-label={`Clear ${id}'s hold`} onClick={() => confirm.ask(true)}>
            Clear hold…
          </button>
        )}
        {action.error && <ErrorBox error={action.error} />}
      </div>
    </div>
  );
}

function Delete({ id }: { id: string }) {
  const confirm = useConfirm();
  const action = useAction();
  return (
    <div className="tracker-delete">
      {confirm.asking ? (
        <Confirm as="span" back="Keep" busy={action.pending} onBack={confirm.back}>
          Delete {id}?{" "}
          <button
            type="button"
            className="danger"
            disabled={action.pending}
            /* Past the leave guard: unsaved edits to a deleted Tracker have nothing to keep. */
            onClick={() => action.run(() => saveItems([{ kind: "tracker", id, item: null }]), () => redirect("/settings/trackers"))}
          >
            Delete tracker
          </button>
        </Confirm>
      ) : (
        <button ref={confirm.opener} type="button" onClick={() => confirm.ask(true)}>
          Delete tracker…
        </button>
      )}
      {action.error && <ErrorBox error={action.error} />}
    </div>
  );
}

