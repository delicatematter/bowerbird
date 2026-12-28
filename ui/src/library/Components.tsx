// The component library: every shared part drawn from fixed sample data, with its name and import. Not in the menu;
// docs/components.md points here. A part shown here is the one the pages use.
import { useState, Fragment } from "react";
import { Banner } from "../banner";
import { BinButton } from "../bin";
import { deleteOf } from "../confirm";
import { AskedMark, ButtonLink, ButtonPrimary, ButtonSecondary } from "../button";
import { ActionList } from "../action-list";
import { ColumnTable } from "../columns";
import { Comparisons } from "../comparison";
import { Empty, ErrorBox, KindTag, Loading, Spinner, StatePill } from "../common";
import { FieldError, UnitInput } from "../fields";
import { BrowseFolder } from "../folder-pick";
import { FormHold, SubmitButton } from "../form-hold";
import { FileCopies } from "../file-copies";
import { atOf } from "../file-keep";
import { Help, tipText } from "../help";
import { ResetIconButton } from "../icons";
import { NotFound } from "../not-found";
import { PageHead } from "../page-head";
import type { Plan } from "../preview";
import { ListPreviewDialog } from "../list-preview";
import { PreviewDialog } from "../preview-dialog";
import { ProfileLevels } from "../profile-levels";
import { Choice, FilterBar, FilterChips, TextFilter } from "../paged-list";
import { Progress } from "../progress";
import { ReleaseTable, type ReleaseRowView } from "../release-table";
import { TrackerAnswers } from "../tracker-answers-table";
import { TrackerLine } from "../tracker-line";
import { SampleMenu } from "../sample-menu";
import { SaveCancel, type Saving } from "../save-cancel";
import { Segment, Segmented } from "../segmented";
import { SetupSteps } from "../setup-steps";
import { StepButtons } from "../step-buttons";
import { STEPS, type Step, type StepMark } from "../onboarding";
import { SettingLine } from "../setting-line";
import { SizePanel } from "../size-slider";
import { Checkbox } from "../checkbox";
import { STATES, type State } from "../states";
import { TagPreviewDialog } from "../tag-preview";
import { FACT_CHOICES, TagRuleDialog } from "../tag-rule-dialog";
import { TitlePreviewDialog } from "../title-preview";
import { WhyTags } from "../title-tags-why";
import { KIDS, TAG_CHANGES } from "./answers";
import { TitleCard } from "../title-card";
import type { Comparison, FileAt, FileCopy, LevelSummary, TitleSummary } from "../types";
import { MoveArrows } from "../move-arrows";
import { RangeScale, RangeTrack, SizeFor } from "../range-track";
import type { RowStyle } from "../row-styles";
import { TableRow } from "../table-row";
import { GB as GB_UNIT } from "../units";
import { CLIENT_STATE_WORDS, STEP_MARK_WORDS, choiceWords, sizeLabel } from "../words";
import { THEME_NAMES, lastPainted, paint } from "../theme";
import { Part, Section } from "./part";
import { SettingsSamples } from "./Settings";
import sample from "./sample.json";

function SampleMenuSample() {
  const [fact, setFact] = useState("genre");
  return <SampleMenu label="Fact" empty="Pick a fact" value={fact} choices={FACT_CHOICES} onPick={setFact} />;
}

const TYPES = ["display", "h1", "title", "h2", "name", "body", "control", "small", "tiny", "code", "entry"] as const;
const TABLE_ROWS: { name: string; look: RowStyle; seeders: number; bytes: number }[] = [
  { name: "Ember Road", look: "plain", seeders: 55, bytes: 8e9 },
  { name: "Quiet Meadow", look: "changed", seeders: 41, bytes: 3e9 },
  { name: "Glass Harbour", look: "current", seeders: 12, bytes: 11e9 },
  { name: "Paper Lanterns", look: "recommended", seeders: 30, bytes: 2e9 },
  { name: "Salt Meridian", look: "off", seeders: 1, bytes: 5e9 },
];

const TONES = ["primary", "info", "attention", "error", "success", "pending", "bad"] as const;

const SAVE_STATES: [string, Saving["now"]][] = [
  ["at rest", undefined],
  ["running", "running"],
  ["done", { ok: true }],
  ["refused", { ok: false, reason: "tracker.alpha.url: required" }],
];
const slowSave = () => new Promise<true>((done) => setTimeout(done, 1500, true));

const COPIES: FileCopy[] = [
  { media_path_id: "movies", path: "Quiet Orchard (1931)/Quiet Orchard (1931) 1080p BluRay.mkv", title_id: "title_1", bytes: 11_700_000_000, resolution: "1080p", no_resolution: null, hdr: "sdr", language: "english", score: 540 },
  { media_path_id: "movies", path: "Quiet Orchard (1931)/Quiet Orchard (1931).mkv", title_id: null, bytes: 4_300_000_000, resolution: "720p", no_resolution: null, hdr: "sdr", language: "english", score: 120 },
];

function KeepSample() {
  const [kept, setKept] = useState<FileAt>();
  return <FileCopies files={COPIES} kept={kept} onKeep={(file) => setKept(atOf(file))} />;
}

const LEVELS: LevelSummary[] = [
  { resolution: "2160p", prefer_hdr: true, two_hours: { min: "8GB", target: "20GB", max: "90GB", on_target_min: "16GB", on_target_max: "24GB" } },
  { resolution: "1080p", two_hours: { min: "2GB", target: "6GB", max: "12GB", on_target_min: "5GB", on_target_max: "7GB" } },
];

const GB_BYTES = 1_000_000_000;

const SIZES = { min: 8 * GB_BYTES, max: 90 * GB_BYTES, target: 20 * GB_BYTES, onTarget: { from: 16 * GB_BYTES, to: 24 * GB_BYTES } };

const TITLE_SAVE = {
  search: null,
  move: null,
  canceled: [],
  ruled_out: [],
  release_names: [],
  deleted: [{ season: 1, folder: "/media/shows/Glass Harbour/Season 01", files: 8, bytes: 24 * GB_BYTES }],
  title: { name: "Glass Harbour", year: 2018 },
};

const RELEASES: ReleaseRowView[] = [
  { name: "Ember.Road.2018.2160p.WEB-DL.DDP5.1.HDR.H.265-GRP", tracker: "Example", sizeText: sizeLabel(18_000_000_000), seeders: 12, score: 950, scoreWas: 700, held: false, state: "Recommended", recommended: true, out: false, fewSeeders: false },
  { name: "Ember.Road.2018.1080p.BluRay.x264-GRP", tracker: "Example", sizeText: sizeLabel(8_000_000_000), seeders: 41, score: 904, state: "Your file", held: true, recommended: false, out: false, fewSeeders: false },
  { name: "Ember.Road.2018.1080p.WEB-DL.DDP5.1.H.264-GRP", tracker: "Example", sizeText: sizeLabel(7_000_000_000), seeders: 55, score: 900, held: false, recommended: false, out: false, fewSeeders: false },
  { name: "Ember.Road.2018.1080p.WEB-DL.FRENCH-GRP", tracker: "Example", sizeText: sizeLabel(6_000_000_000), seeders: 30, score: 880, held: false, recommended: false, out: true, fewSeeders: false, reason: "Language" },
  { name: "Ember.Road.2018.720p.HDTV.x264-GRP", tracker: "Example", sizeText: sizeLabel(2_000_000_000), seeders: 2, score: 600, held: false, recommended: false, out: true, fewSeeders: true },
];


const GB = 1_000_000_000;

const STEP_MARKS: Partial<Record<Step, { mark: StepMark; word?: string }>> = {
  import: { mark: "skipped", word: STEP_MARK_WORDS.skipped },
  paths: { mark: "done" },
  client: { mark: "failed", word: CLIENT_STATE_WORDS.down },
};

const RANGE = { min: 4 * GB, aim: 10 * GB, max: 45 * GB, band: 2 * GB };

const SIDE = { beside_another: false, bytes_per_hour: 2 * GB, hdr: "sdr", language: "original", level: 1, resolution: "1080p", source: "web_dl", target: null, tracker: null } as const;

const COMPARED: Comparison[] = [
  {
    better: true,
    decided: "score",
    parts: "S05E03",
    reason: "score_up",
    min_increase: 200,
    held: { ...SIDE, score: { total: 541, parts: [] } },
    release: { ...SIDE, source: "blu_ray", bytes_per_hour: 3_200_000_000, score: { total: 812, parts: [] } },
  },
];

const PREVIEWED: Plan = {
  searches: 263,
  unknown: 12,
  replacements: ["S01", "S02"].map((parts) => ({
    title_id: parts,
    title: "Glass Harbour",
    parts,
    held: { name: `Glass.Harbour.${parts}.1080p.WEB-DL.H.264-GRP`, bytes: 16_200_000_000, score: 1000 },
    release: { name: `Glass.Harbour.${parts}.2160p.WEB-DL.DV.HDR.H.265-GRP`, bytes: 52_700_000_000, score: 6250 },
    searched_at: "2026-12-18T20:00:00Z",
  })),
};

export function Components() {
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [tab, setTab] = useState("all");
  const [on, setOn] = useState(true);
  const [checked, setChecked] = useState(false);
  const [name, setName] = useState("");
  const [sort, setSort] = useState("added");
  const [previewing, setPreviewing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [following, setFollowing] = useState(false);
  const [tagging, setTagging] = useState<"preview" | "rule">();
  const [theme, setTheme] = useState(lastPainted);
  const cards = sample.cards as unknown as TitleSummary[];
  return (
    <section>
      <PageHead title="Components" />

      <Section title="Theme">
        <Part name="appearance.theme" from="themes.json">
          <Segmented label="Theme" radio>
            {THEME_NAMES.map((name) => (
              <Segment
                key={name}
                on={name === theme}
                onClick={() => {
                  paint(name);
                  setTheme(name);
                }}
              >
                {choiceWords(name)}
              </Segment>
            ))}
          </Segmented>
        </Part>
      </Section>

      <Section title="Text">
        <Part name=".type-*" from="style.css">
          <div className="part-rows">
            {TYPES.map((type) => (
              <div key={type} className="part-row">
                <code className="type-code tone-info">type-{type}</code>
                <span className={`type-${type} tone-primary`}>Glass Harbour 2160p</span>
              </div>
            ))}
          </div>
        </Part>
        <Part name=".tone-*" from="style.css">
          <div className="part-rows">
            {TONES.map((tone) => (
              <div key={tone} className="part-row">
                <code className="type-code tone-info">tone-{tone}</code>
                <span className={`type-body tone-${tone}`}>Glass Harbour 2160p</span>
              </div>
            ))}
          </div>
        </Part>
      </Section>

      <Section title="Controls">
        <Part name="ButtonPrimary" from="button.tsx">
          <ButtonPrimary>Save</ButtonPrimary>
        </Part>
        <Part name="ButtonSecondary" from="button.tsx">
          <div className="part-line">
            <ButtonSecondary>Scan</ButtonSecondary>
            <ButtonSecondary disabled>Scan</ButtonSecondary>
            <ButtonSecondary ask={() => new Promise((done) => setTimeout(done, 1500, { ok: true }))}>Check</ButtonSecondary>
            <AskedMark asked={{ ok: true }} />
            <AskedMark asked={{ ok: false, reason: tipText("reached.down") }} />
          </div>
        </Part>
        <Part name="SaveCancel" from="save-cancel.tsx">
          {SAVE_STATES.map(([state, now]) => (
            <div key={state} className="part-row">
              <code className="type-code tone-info">{state}</code>
              <SaveCancel submit="Apply" saving={{ now, run: () => Promise.resolve() }} idle={state === "done"} onSave={slowSave} onCancel={() => undefined} />
            </div>
          ))}
          <div className="part-row">
            <code className="type-code tone-info">live</code>
            <SaveCancel onSave={slowSave} onCancel={() => undefined} />
          </div>
        </Part>
        <Part name="confirm of a button" from="confirm.tsx">
          <div className="part-line">
            <ButtonSecondary confirm={{ ...deleteOf("Profile Example"), text: "Also deletes its Trackers" }} onClick={() => new Promise((done) => setTimeout(done, 1500))}>
              Delete…
            </ButtonSecondary>
            <ButtonSecondary confirm={{ title: "Retry Example's sign-in?", action: "Retry sign-in", harmless: true }} onClick={() => undefined}>
              Retry sign-in…
            </ButtonSecondary>
          </div>
        </Part>
        <Part name="ButtonLink" from="button.tsx">
          <ButtonLink>Clear filters</ButtonLink>
        </Part>
        <Part name=".control-small" from="style.css">
          <div className="part-line">
            <input className="control-small" aria-label="Tag" placeholder="Add Tag" />
            <button type="button" className="control-small">
              Edit
            </button>
          </div>
        </Part>
        <Part name="BrowseFolder" from="folder-pick.tsx">
          <BrowseFolder folder="/media" label="path" onPick={() => undefined} />
        </Part>
        <Part name="BinButton" from="bin.tsx">
          <BinButton what="Profile Example" onDelete={() => undefined} />
        </Part>
        <Part name="ResetIconButton" from="icons.tsx">
          <ResetIconButton />
        </Part>
        <Part name="Checkbox" from="checkbox.tsx">
          <div className="part-line">
            <Checkbox type="switch" on={on} label="On" onChange={setOn} />
            <Checkbox type="switch" on={false} label="Off" onChange={() => undefined} disabled />
          </div>
        </Part>
        <Part name="UnitInput" from="fields.tsx">
          <div className="part-line">
            <UnitInput label="Size" stored="8GB" unit={GB_UNIT} onChange={() => {}} />
          </div>
        </Part>
        <Part name="SampleMenu" from="sample-menu.tsx">
          <SampleMenuSample />
        </Part>
        <Part name="MoveArrows" from="move-arrows.tsx">
          <MoveArrows place="1st" name="example" down={() => {}} />
        </Part>
        <Part name="RangeTrack" from="range-track.tsx">
          <RangeScale />
          <RangeTrack range={RANGE} />
        </Part>
        <Part name="SizePanel" from="size-slider.tsx" wide>
          <SizePanel heading="24 GB, target 20 GB" sizes={SIZES} scale={90 * GB_BYTES} held={24 * GB_BYTES} label="This file, 24 GB" />
        </Part>
        <Part name="SettingLine" from="setting-line.tsx" wide>
          <div className="setting-lines">
            <SettingLine label="Media path" changed actions={<ButtonSecondary onClick={() => {}}>Move to…</ButtonSecondary>}>
              Films
            </SettingLine>
          </div>
        </Part>
        <Part name="SizeFor" from="range-track.tsx">
          <SizeFor range={RANGE} minutes={90} />
        </Part>
        <Part name="Help" from="help.tsx">
          <Help tip="auth.oidc" about="auth.oidc" />
        </Part>
      </Section>

      <Section title="Words">
        <Part name="StatePill" from="common.tsx">
          <div className="part-line">
            {(Object.keys(STATES) as State[]).map((state) => (
              <StatePill key={state} state={state} />
            ))}
          </div>
        </Part>
        <Part name="KindTag" from="common.tsx">
          <div className="part-line">
            <KindTag kind="film" />
            <KindTag kind="show" />
          </div>
        </Part>
        <Part name=".differs" from="style.css">
          <span className="differs">2160p</span>
        </Part>
        <Part name=".nav-count" from="style.css">
          <div className="part-line">
            <span className="nav-count">5</span>
            <span className="nav-count alert">5</span>
          </div>
        </Part>
      </Section>

      <Section title="Tabs and filters">
        <Part name="Segmented" from="segmented.tsx">
          <Segmented label="Media path">
            {[
              ["all", "Everything", 6],
              ["movies", "Movies", 5],
              ["series", "Series", 1],
              ["standup", "Standup", 0],
            ].map(([id, label, count]) => (
              <Segment key={id} on={tab === id} count={count} onClick={() => setTab(String(id))}>
                {label}
              </Segment>
            ))}
          </Segmented>
        </Part>
        <Part name="SetupSteps" from="setup-steps.tsx">
          <SetupSteps current="#scan" steps={STEPS.map(({ step, title }) => ({ title, to: `#${step}`, ...STEP_MARKS[step], closed: step === "complete" }))} />
        </Part>
        <Part name="NotFound" from="not-found.tsx" wide>
          <NotFound />
        </Part>
        <Part name="FilterBar" from="paged-list.tsx">
          <FilterBar
            open={filtersOpen}
            onOpen={setFiltersOpen}
            filters={
              <>
                <Choice label="Kind" value="" options={[{ label: "Any kind", value: "" }]} onChange={() => undefined} />
                <label className="filter-check">
                  <Checkbox type="switch" label="Locked" on={checked} onChange={setChecked} />
                  Locked
                </label>
              </>
            }
          >
            <TextFilter label="Filter by name" value={name} onChange={setName} />
            <Choice label="Sort" value={sort} options={[{ label: "Recently added", value: "added" }, { label: "Name", value: "name" }]} onChange={setSort} />
          </FilterBar>
        </Part>
        <Part name="FilterChips" from="paged-list.tsx">
          <FilterChips
            chips={[
              { key: "kind", label: "Films", remove: () => undefined },
              { key: "tag", label: "Tag standup", remove: () => undefined },
            ]}
            clear={() => undefined}
          />
        </Part>
      </Section>

      <Section title="Tables">
        <Part name="table" from="style.css">
          <ColumnTable columns={{ name: "components", widths: [null, "160px", "180px", "100px", "90px"] }}>
            <thead>
              <TableRow rowStyle="head">
                <th>Name</th>
                <th>Row</th>
                <th>Tags</th>
                <th className="num">Seeders</th>
                <th className="num">Size</th>
              </TableRow>
            </thead>
            <tbody>
              {TABLE_ROWS.map((row) => (
                <Fragment key={row.name}>
                  <TableRow rowStyle={row.look}>
                    <td>{row.name}</td>
                    <td><code className="type-code">{`tr.${row.look}`}</code></td>
                    <td>
                      <span className="tag">2160p</span> <span className="tag">HDR</span>
                    </td>
                    <td className={row.look === "off" ? "num tone-bad" : "num"}>{row.seeders}</td>
                    <td className="num">{sizeLabel(row.bytes)}</td>
                  </TableRow>
                  {row.look === "current" && (
                    <TableRow rowStyle="more">
                      <td colSpan={5}>
                        <table className="comparison-table">
                          <thead>
                            <TableRow rowStyle="head">
                              <th />
                              <th>Your file</th>
                              <th>New file</th>
                            </TableRow>
                          </thead>
                          <tbody>
                            <TableRow rowStyle="plain">
                              <th scope="row">Resolution</th>
                              <td>1080p</td>
                              <td>
                                <span className="differs">2160p</span>
                              </td>
                            </TableRow>
                            <TableRow rowStyle="decided">
                              <th scope="row">Score</th>
                              <td>900</td>
                              <td>950</td>
                            </TableRow>
                          </tbody>
                        </table>
                      </td>
                    </TableRow>
                  )}
                </Fragment>
              ))}
            </tbody>
          </ColumnTable>
        </Part>
        <Part name="ProfileLevels" from="profile-levels.tsx">
          <ProfileLevels levels={LEVELS} />
        </Part>
        <Part name="ReleaseTable" from="release-table.tsx">
          <ReleaseTable rows={RELEASES} quality={false} score={true} />
        </Part>
        <Part name="TrackerAnswers" from="tracker-answers-table.tsx">
          <TrackerAnswers
            terms={[
              { indexer_id: "juniperbay", terms: "imdbid=tt0000042", releases: 0 },
              { indexer_id: "juniperbay", terms: "Glass Harbour 2021", releases: 2 },
              { indexer_id: "fernlight", terms: "imdbid=tt0000042", releases: 0, failed: "unanswered" },
            ]}
          />
        </Part>
        <Part name="TrackerLine" from="tracker-line.tsx">
          <TrackerLine
            list={{
              asking: ["ashgrove"],
              terms: [
                { indexer_id: "fernlight", terms: "Glass Harbour 2021", releases: 0, failed: "unanswered" },
                { indexer_id: "juniperbay", terms: "Glass Harbour 2021", releases: 2 },
              ],
              unsearched: [],
            }}
          />
        </Part>
        <Part name="Comparisons" from="comparison.tsx">
          <Comparisons compared={COMPARED} />
        </Part>
        <Part name="ActionList" from="action-list.tsx">
          <ActionList
            groups={[
              { key: "fill", head: "Fill missing", figures: ["2 downloads", "33GB"], lines: [{ key: "a", name: "Glass Harbour (2018) · S02E01–E08", detail: "24GB" }] },
              { key: "storage", head: "Storage change", figures: ["+44GB"] },
            ]}
          />
        </Part>
        <Part name="FileCopies" from="file-copies.tsx">
          <KeepSample />
        </Part>
      </Section>

      <Section title="Dialogs">
        <Part name="PreviewDialog" from="preview-dialog.tsx">
          <button type="button" className="primary" onClick={() => setPreviewing(true)}>
            Preview
          </button>
          {previewing && (
            <PreviewDialog plan={PREVIEWED} onSave={() => setPreviewing(false)} onCancel={() => setPreviewing(false)} />
          )}
        </Part>
        <Part name="ListPreviewDialog" from="list-preview.tsx">
          <button type="button" className="primary" onClick={() => setFollowing(true)}>
            Preview
          </button>
          {following && <ListPreviewDialog name="sunday-films" submit="Add List" counts={{ total: 214, known: 151, away: 6, barred: 0, unidentified: 3, wanted: 54 }} onSave={() => setFollowing(false)} onCancel={() => setFollowing(false)} />}
        </Part>
        <Part name="TitlePreviewDialog" from="title-preview.tsx">
          <button type="button" className="primary" onClick={() => setSaving(true)}>
            Preview
          </button>
          {saving && <TitlePreviewDialog plan={TITLE_SAVE} settings={[{ name: "Season 1", now: "Wanted, 8 of 8", after: "Not wanted, 0 of 8" }]} onSave={() => setSaving(false)} onCancel={() => setSaving(false)} />}
        </Part>
        <Part name="TagPreviewDialog" from="tag-preview.tsx">
          <button type="button" className="primary" onClick={() => setTagging("preview")}>
            Preview
          </button>
          {tagging === "preview" && <TagPreviewDialog changes={TAG_CHANGES} onSave={() => setTagging(undefined)} onCancel={() => setTagging(undefined)} />}
        </Part>
        <Part name="TagRuleDialog" from="tag-rule-dialog.tsx">
          <button type="button" className="primary" onClick={() => setTagging("rule")}>
            Edit
          </button>
          {tagging === "rule" && <TagRuleDialog rule={KIDS} taken={[]} onDone={() => setTagging(undefined)} onClose={() => setTagging(undefined)} />}
        </Part>
        <Part name="WhyTags" from="title-tags-why.tsx">
          <WhyTags tags={[{ tag: "kids", origin: "rule", shown: true, given_by: [{ rule_set: "built-in", rule: "Kids" }] }]} />
        </Part>
      </Section>

      <SettingsSamples />

      <Section title="Messages">
        <Part name="Banner" from="banner.tsx">
          <Banner
            label="Sample"
            lines={[
              { key: "trackers", text: sample.banner, to: "#", fix: "Trackers" },
              { key: "paths", text: sample.bannerPaths, to: "#", fix: "Media paths" },
            ]}
          />
        </Part>
        <Part name="ErrorBox" from="common.tsx">
          <ErrorBox>
            <p>{sample.error}</p>
          </ErrorBox>
        </Part>
        <Part name="FieldError in a FormHold" from="form-hold.tsx">
          <FormHold>
            <FieldError>{sample.fieldError}</FieldError>
            <SubmitButton>Save</SubmitButton>
          </FormHold>
        </Part>
      </Section>

      <Section title="States">
        <Part name="Empty" from="common.tsx">
          <Empty title="No Wants" />
        </Part>
        <Part name="Loading" from="common.tsx">
          <Loading />
        </Part>
        <Part name="Spinner" from="common.tsx">
          <Spinner />
        </Part>
        <Part name="StepButtons" from="step-buttons.tsx" wide>
          {([undefined, "working", "confirmed"] as const).map((mark) => (
            <StepButtons key={mark ?? "rest"} next={{ mark, stands: () => true, press: () => undefined }} now={{ given: true }} onNext={() => undefined} skip={<ButtonSecondary>Skip</ButtonSecondary>} />
          ))}
        </Part>
      </Section>

      <Section title="Titles">
        <Part name="TitleCard" from="title-card.tsx">
          <ul className="grid">
            {cards.map((card) => (
              <TitleCard key={card.title.id} summary={card} to="#" />
            ))}
          </ul>
        </Part>
        <Part name="Progress" from="progress.tsx">
          <div className="part-bars">
            <Progress value={0.6} />
            <Progress />
            <Progress held={14} value={5} total={24} />
            <Progress value={0.4} queued />
            <Progress value={184} total={1615} label="184 of 1,615 files" />
          </div>
          <Progress style="film" label="Calculating…" />
          {[0, 0.5, 1].map((share) => (
            <Progress key={share} style="film" value={share} />
          ))}
          <Progress style="film" frames={["held", "held", "fetching", "fetching", "wanted", "empty", "off"]} value={0.5} />
          <Progress style="reel" value={0} label="412 files so far" />
          {["1,655", "3,310"].map((done, at) => (
            <Progress key={done} style="reel" value={at + 1} total={2} label={`${done} of 3,310 Titles`} />
          ))}
        </Part>
      </Section>
    </section>
  );
}
