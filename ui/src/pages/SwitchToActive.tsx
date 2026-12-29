// Switch to Active: the Titles that do not meet their Profile, and what becomes of them. BEHAVIORS 5.13.
import { useEffect, useState } from "react";
import { call } from "../api";
import { openLibraryBehind } from "../blackout";
import { ButtonLink, ButtonSecondary } from "../button";
import { FROM_SETUP } from "../compare";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, KindMark, Spinner, Year, toOperationError, useLoad } from "../common";
import { FieldError } from "../fields";
import { leastWait } from "../least-wait";
import { restarted } from "../live";
import { PageHead } from "../page-head";
import { ProfileSelect } from "../profile-select";
import { Progress } from "../progress";
import { Link, navigate, redirect, useLocation } from "../router";
import { SaveButton, useSaving } from "../save-cancel";
import { saveSettings } from "../settings-save";
import { choicesOf, leadWords, missingWords, qualityWords, rowsNow, type Judged } from "../switch-active";
import { TableRow } from "../table-row";
import type { LeaveUpgrades, OperationError, ShadowLeaveOutput, ShadowPlanInput, ShadowPlanOutput, TitleUpdateOutput, UnmetTitle } from "../types";
import { CHECKING_LABEL, CONTINUE_IN_SHADOW, SETUP_COMPLETE, SWITCHING_TO_ACTIVE, SWITCH_TO_ACTIVE, shownError, sizeLabel, withoutYear } from "../words";
import { fieldAt, useSettings } from "./SettingsBlocks";

const askPlan = (input: ShadowPlanInput) => call<ShadowPlanOutput>("shadow_plan", input);

/** Its address in Active, which a switch passes through on its way to the Library. */
export function SwitchedToActive() {
  useEffect(() => redirect("/"), []);
  return null;
}

export function SwitchToActive() {
  const loaded = useLoad(
    "shadow_plan",
    async () => {
      const began = Date.now();
      return { began, plan: await leastWait(askPlan({})) };
    },
    (change) => change.kind === "event" && change.event.name === "title.shadow_matched",
  );
  const fromSetup = useLocation().query.has(FROM_SETUP);
  const settings = useSettings();
  const saving = useSaving();
  const [judged, setJudged] = useState<ReadonlyMap<string, Judged>>(new Map());
  const [leaving, setLeaving] = useState<LeaveUpgrades>();
  const [refused, setRefused] = useState<{ upgrades: LeaveUpgrades; error: OperationError }>();
  if (loaded.status === "loading")
    return (
      <section className="switch-page">
        <PageHead title={SWITCH_TO_ACTIVE} />
        <Progress style="film" label={CHECKING_LABEL} />
      </section>
    );
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { plan, began } = loaded.value;
  const rows = rowsNow(plan, began, judged);
  const off = settings.status !== "ready" || fieldAt(settings.value.fields, "server.mode")?.pinned != null;

  const setProfile = async (row: UnmetTitle, profile_id: string) => {
    await call<TitleUpdateOutput>("title_update", { title_id: row.title_id, profile_id });
    const at = Date.now();
    const { unmet } = await askPlan({ title_id: row.title_id });
    setJudged((all) => new Map(all).set(row.title_id, { at, row: unmet[0] }));
  };
  /** Whether it switched; a refusal stands beside its button. */
  const leave = async (upgrades: LeaveUpgrades): Promise<boolean> => {
    setRefused(undefined);
    setLeaving(upgrades);
    try {
      await call<ShadowLeaveOutput>("shadow_leave", { upgrades });
      const saved = await saveSettings({ values: { "server.mode": "active" } });
      await openLibraryBehind(SWITCHING_TO_ACTIVE, saved.restarting ? restarted(saved.restart_in ?? 0) : undefined);
      return true;
    } catch (failed) {
      setLeaving(undefined);
      setRefused({ upgrades, error: toOperationError(failed) });
      return false;
    }
  };

  const downloads = missingWords(plan.missing_titles);
  return (
    <section className={rows.length > 0 ? "switch-page fill-window" : "switch-page"}>
      <PageHead title={SWITCH_TO_ACTIVE} actions={<ButtonLink disabled={!!leaving} onClick={() => (fromSetup ? void openLibraryBehind(SETUP_COMPLETE) : navigate("/"))}>{CONTINUE_IN_SHADOW}</ButtonLink>} />
      {plan.titles > 0 && (
        <p>
          <b>{leadWords(rows.length, plan.titles)}</b>
        </p>
      )}
      {rows.length > 0 && <UnmetTable rows={rows} disabled={!!leaving} onProfile={setProfile} />}
      {downloads && <p className="tone-info">{downloads}</p>}
      {rows.length > 0 ? (
        <div className="switch-tiles">
          {choicesOf(rows).map(({ upgrades, title, words, button }) => (
            <div key={upgrades} className="panel switch-tile">
              <h3 className="type-name tone-primary">{title}</h3>
              <p className="tone-info">{words}</p>
              <div className="switch-press">
                <ButtonSecondary disabled={off || (leaving && leaving !== upgrades)} ask={() => leave(upgrades).then(() => undefined)}>
                  {button}
                </ButtonSecondary>
                {refused?.upgrades === upgrades && (
                  <FieldError role="alert">{shownError(refused.error.message)}</FieldError>
                )}
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div className="switch-press">
          <SaveButton submit={SWITCH_TO_ACTIVE} saving={saving} disabled={off} onSave={() => leave("skip")} />
          {refused && (
            <FieldError role="alert">{shownError(refused.error.message)}</FieldError>
          )}
        </div>
      )}
    </section>
  );
}

const COLUMNS: Columns = {
  name: "switch-active",
  widths: [null, "160px", "176px", "120px", "120px", "290px"],
  narrow: [null, "135px", "155px", "90px", "105px", "225px"],
};

function UnmetTable(props: { rows: UnmetTitle[]; disabled: boolean; onProfile: (row: UnmetTitle, profileId: string) => Promise<void> }) {
  return (
    <div className="panel switch-list scroll-box">
      {/* A phone's two columns, in place of the table's own heads. */}
      <div className="switch-heads type-name tone-primary" aria-hidden="true">
        <span>Title</span>
        <span>Yours</span>
        <span>Target</span>
      </div>
      <ColumnTable columns={COLUMNS} className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>Your quality</th>
            <th>Target quality</th>
            <th className="num">Your size</th>
            <th className="num">Target size</th>
            <th>Selected profile</th>
          </TableRow>
        </thead>
        <tbody>
          {props.rows.map((row) => (
            <UnmetRow key={row.title_id} row={row} disabled={props.disabled} onProfile={props.onProfile} />
          ))}
        </tbody>
      </ColumnTable>
    </div>
  );
}

function UnmetRow({ row, disabled, onProfile }: { row: UnmetTitle; disabled: boolean; onProfile: (row: UnmetTitle, profileId: string) => Promise<void> }) {
  /** Picked, while it is saved and judged. */
  const [picked, setPicked] = useState<string>();
  const [refused, setRefused] = useState<OperationError>();
  const { yours, target } = qualityWords(row);
  const name = withoutYear(row.name, row.year);
  return (
    <TableRow rowStyle="plain" opens>
      <td>
        <span className="switch-name">
          <KindMark kind={row.kind} />
          <span>
            <Link to={`/titles/${row.title_id}`}>{name}</Link>
            {row.year != null && (
              <span className="tone-info">
                {" "}
                (<Year year={row.year} />)
              </span>
            )}
          </span>
        </span>
      </td>
      <td data-label="Quality">{yours}</td>
      <td className={row.quality_met ? undefined : "tone-attention"}>{target}</td>
      <td className="num" data-label="Size">
        {sizeLabel(row.bytes)}
      </td>
      <td className={row.quality_met ? "num tone-attention" : "num"}>{row.target_bytes != null && sizeLabel(row.target_bytes)}</td>
      <td data-label="Profile">
        <ProfileSelect
          alone
          label={`Profile of ${name}`}
          value={picked ?? row.profile_id}
          disabled={disabled || picked !== undefined}
          beside={<span className="switch-busy">{picked !== undefined && <Spinner />}</span>}
          onChange={(profileId) => {
            setPicked(profileId);
            setRefused(undefined);
            void onProfile(row, profileId)
              .catch((failed: unknown) => setRefused(toOperationError(failed)))
              .finally(() => setPicked(undefined));
          }}
        />
        {refused && (
          <FieldError role="alert">{shownError(refused.message)}</FieldError>
        )}
      </td>
    </TableRow>
  );
}
