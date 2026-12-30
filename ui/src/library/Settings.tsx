// Settings in the library: the pages' own parts on the samples in answers.ts, so a sample cannot drift from its page.
import { useState, type MouseEvent, type ReactNode } from "react";
import { Page } from "../App";
import { DraftProvider, FieldEditor, PlainRow, SaveBar, errorLookup, type Access } from "../fields";
import { PageHead, SettingsGroup } from "../page-head";
import { ConfigList, Feedback, LetsEncrypt, Server, MediaPaths, MetadataSources, fieldAt, useDownloadChecks, useSavedLibrary } from "../pages/SettingsBlocks";
import { SettingsLayout, SettingsPane } from "../pages/Settings";
import { useFeedbackSent } from "../pages/FeedbackSent";
import { Schedules } from "../pages/Schedules";
import { Automations } from "../pages/Automations";
import { Scoring } from "../pages/Tuner";
import { WarningItem } from "../pages/Warnings";
import { at } from "../tree";
import { savedOf, type Engine, type SavedScoring } from "../tuner";
import type { Field } from "../types";
import { PROFILES, SETTINGS, USER, VALUES, WARNINGS } from "./answers";
import { Part, Section } from "./part";

const nothing = () => undefined;
const never = () => Promise.resolve(false as const);
const AT_REST = { run: () => Promise.resolve() };

/** One key for each control a row can hold. */
const CONTROLS = [
  "qbittorrent.url",
  "qbittorrent.category",
  "qbittorrent.password",
  "tmdb.rate_limit.at_once",
  "tmdb.rate_limit.calls",
  "downloads.stuck_after",
  "storage.delete_files_of_removed_titles",
  "server.log_level",
  "engine.languages",
  "qbittorrent.path_mappings",
];

/** The keys drawn in a state, by what puts them there. */
const EDITED = { "downloads.stuck_after": "3d", "storage.allow_unchecked_files": true };
const REFUSED = [{ field: "qbittorrent.url", message: "not an http or https address" }];
const STATES = [...Object.keys(EDITED), "qbittorrent.url", "server.listen"];

function Rows({ title, keys, edits = {}, refused = [] }: { title: string; keys: string[]; edits?: Record<string, unknown>; refused?: typeof REFUSED }) {
  const [edited, setEdited] = useState(edits);
  const access: Access = {
    read: (key) => ({ value: key in edited ? edited[key] : at(VALUES, key), original: at(VALUES, key) }),
    write: (key, value) => setEdited((now) => ({ ...now, [key]: value })),
    ...errorLookup(refused),
  };
  const fields = keys.map((key) => fieldAt(SETTINGS, key)).filter((field): field is Field => field !== undefined);
  return (
    <SettingsGroup title={title}>
      {fields.map((field) => (
        <FieldEditor key={field.key} field={field} access={access} />
      ))}
    </SettingsGroup>
  );
}

function ScoringSample() {
  const saved = savedOf(VALUES.engine as Engine, VALUES.scoring as SavedScoring, [], PROFILES, []);
  const [draft, setDraft] = useState(saved.draft);
  const edit = (change: (next: typeof draft) => void) => {
    const next = structuredClone(draft);
    change(next);
    setDraft(next);
  };
  return <Scoring draft={draft} saved={saved} fields={SETTINGS} edit={edit} refusalAt={nothing} />;
}

/** The Settings pages whole, the side list picking one; a link out of Settings stays here. */
function Pages() {
  const [path, setPath] = useState("/settings/storage");
  const follow = (event: MouseEvent) => {
    const to = (event.target as Element).closest("a")?.getAttribute("href");
    if (!to?.startsWith("/")) return;
    event.preventDefault();
    event.stopPropagation();
    if (to.startsWith("/settings/")) setPath(to.replace(/[?#].*/, ""));
  };
  return (
    <div onClickCapture={follow}>
      <SettingsLayout path={path}>
        <Page key={path} path={path} mode="shadow" user={USER} onChanged={nothing} onTitleTab={nothing} />
      </SettingsLayout>
    </div>
  );
}

/** A part drawn as wide as on its page, its rows on the Settings key column. */
function View({ name, from, children }: { name: string; from: string; children: ReactNode }) {
  return (
    <Part name={name} from={from} wide>
      <SettingsPane>{children}</SettingsPane>
    </Part>
  );
}

export function SettingsSamples() {
  const sent = useFeedbackSent();
  const folders = useDownloadChecks(useSavedLibrary());
  return (
    <>
      <Section title="Settings" bare>
        <View name="SettingsGroup, FieldEditor" from="page-head.tsx, fields.tsx">
          <DraftProvider onSaved={nothing}>
            <Rows title="Controls" keys={CONTROLS} />
          </DraftProvider>
        </View>
        <View name="FieldEditor: changed, refused, pinned" from="fields.tsx">
          <DraftProvider onSaved={nothing}>
            <Rows title="States" keys={STATES} edits={EDITED} refused={REFUSED} />
          </DraftProvider>
        </View>
        <View name="PlainRow" from="fields.tsx">
          <SettingsGroup title="Build">
            <PlainRow name="Version">0.3.0</PlainRow>
          </SettingsGroup>
        </View>
        <View name="PageHead, SaveBar" from="page-head.tsx, fields.tsx">
          <SaveBar where="top" changes={2} saving={AT_REST} onSave={never} onCancel={nothing} />
          <PageHead title="Downloads" />
        </View>
        <View name="SettingsGroup, SaveBar in its head" from="page-head.tsx, fields.tsx">
          <SettingsGroup title="Library" add={<SaveBar where="head" changes={2} saving={AT_REST} onSave={never} onCancel={nothing} />}>
            <PlainRow name="Version">0.3.0</PlainRow>
          </SettingsGroup>
        </View>
        <View name="ConfigList" from="pages/SettingsBlocks.tsx">
          <ConfigList kind="jellyfin_sink" />
        </View>
        <View name="MediaPaths" from="pages/SettingsBlocks.tsx">
          <DraftProvider onSaved={nothing}>
            <MediaPaths folders={folders} />
          </DraftProvider>
        </View>
        <View name="Server, LetsEncrypt" from="pages/SettingsBlocks.tsx">
          <DraftProvider onSaved={nothing}>
            <Server />
            <LetsEncrypt />
          </DraftProvider>
        </View>
        <View name="Automations" from="pages/Automations.tsx">
          <Automations />
        </View>
        <View name="MetadataSources, Feedback" from="pages/SettingsBlocks.tsx">
          <DraftProvider onSaved={nothing}>
            <MetadataSources />
            <Feedback sent={sent} />
          </DraftProvider>
        </View>
        <View name="Schedules" from="pages/Schedules.tsx">
          <DraftProvider onSaved={nothing}>
            <Schedules />
          </DraftProvider>
        </View>
        <View name="WarningItem" from="pages/Warnings.tsx">
          <ul className="warnings">
            {WARNINGS.map((warning) => (
              <WarningItem key={warning.id} warning={warning} />
            ))}
          </ul>
        </View>
        <View name="Scoring" from="pages/Tuner.tsx">
          <ScoringSample />
        </View>
      </Section>
      <Section title="Settings pages" bare>
        <Pages />
      </Section>
    </>
  );
}
