// Switch to Active: the Titles that do not meet their Profile, and what becomes of them. BEHAVIORS 5.13.
import { useEffect, useState } from "react";
import { call } from "../api";
import { ButtonLink, ButtonSecondary } from "../button";
import { ColumnTable, type Columns } from "../columns";
import { ErrorBox, KindMark, Loading, Spinner, Year, toOperationError, useLoad } from "../common";
import { restarted } from "../live";
import { PageHead } from "../page-head";
import { ProfileSelect } from "../profile-select";
import { Link, navigate, redirect } from "../router";
import { SaveButton, useSaving } from "../save-cancel";
import { saveSettings } from "../settings-save";
import { choicesOf, leadWords, missingWords, qualityWords, rowsNow, type Judged } from "../switch-active";
import { TableRow } from "../table-row";
import type { LeaveUpgrades, OperationError, ShadowLeaveOutput, ShadowPlanInput, ShadowPlanOutput, TitleSaveOutput, UnmetTitle } from "../types";
import { CONTINUE_IN_SHADOW, SWITCH_TO_ACTIVE, isShow, sizeLabel, wholeNumber, withoutYear } from "../words";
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
      return { began, plan: await askPlan({}) };
    },
    (change) => change.kind === "event" && change.event.name === "release_shadowed",
  );
  const settings = useSettings();
  const saving = useSaving(SWITCH_TO_ACTIVE);
  const [judged, setJudged] = useState<ReadonlyMap<string, Judged>>(new Map());
  const [leaving, setLeaving] = useState<LeaveUpgrades>();
  const [error, setError] = useState<OperationError>();
  if (loaded.status === "loading") return <Loading />;
  if (loaded.status === "failed") return <ErrorBox error={loaded.error} />;
  const { plan, began } = loaded.value;
  const rows = rowsNow(plan, began, judged);
  const off = settings.status !== "ready" || fieldAt(settings.value.fields, "server.mode")?.pinned != null;

  const setProfile = async (row: UnmetTitle, profile_id: string) => {
    setError(undefined);
    try {
      await call<TitleSaveOutput>("title_save", { title_id: row.title_id, profile_id });
      const at = Date.now();
      const { unmet } = await askPlan({ title_id: row.title_id });
      setJudged((all) => new Map(all).set(row.title_id, { at, row: unmet[0] }));
    } catch (failed) {
      setError(toOperationError(failed));
    }
  };
  /** Whether it switched. */
  const leave = async (upgrades: LeaveUpgrades): Promise<boolean> => {
    setError(undefined);
    setLeaving(upgrades);
    try {
      await call<ShadowLeaveOutput>("shadow_leave", { upgrades });
      const saved = await saveSettings({ values: { "server.mode": "active" } });
      if (saved.restarting) await restarted(saved.restart_in ?? 0);
      navigate("/");
      return true;
    } catch (failed) {
      setError(toOperationError(failed));
      setLeaving(undefined);
      return false;
    }
  };

  const downloads = missingWords(plan.missing);
  return (
    <section className={rows.length > 0 ? "switch-page fill-window" : "switch-page"}>
      <PageHead title={SWITCH_TO_ACTIVE} actions={<ButtonLink disabled={!!leaving} onClick={() => navigate("/")}>{CONTINUE_IN_SHADOW}</ButtonLink>} />
      {plan.titles > 0 && (
        <p>
          <b>{leadWords(rows.length, plan.titles)}</b>
        </p>
      )}
      {rows.length > 0 && <UnmetTable rows={rows} disabled={!!leaving} onProfile={setProfile} />}
      {downloads && <p className="tone-info">{downloads}</p>}
      {error && <ErrorBox error={error} />}
      {rows.length > 0 ? (
        <div className="switch-tiles">
          {choicesOf(rows).map(({ upgrades, title, words, button }) => (
            <div key={upgrades} className="panel switch-tile">
              <h3 className="type-name tone-primary">{title}</h3>
              <p className="tone-info">{words}</p>
              <ButtonSecondary disabled={off || (leaving && leaving !== upgrades)} ask={() => leave(upgrades).then(() => undefined)}>
                {button}
              </ButtonSecondary>
            </div>
          ))}
        </div>
      ) : (
        <div className="actions">
          <SaveButton submit={SWITCH_TO_ACTIVE} saving={saving} disabled={off} onSave={async () => ((await leave("skip")) ? {} : false)} />
        </div>
      )}
    </section>
  );
}

const COLUMNS: Columns = {
  name: "switch-active",
  widths: [null, "160px", "176px", "120px", "120px", "250px"],
  narrow: [null, "135px", "155px", "90px", "105px", "225px"],
};

function UnmetTable(props: { rows: UnmetTitle[]; disabled: boolean; onProfile: (row: UnmetTitle, profileId: string) => Promise<void> }) {
  return (
    <div className="panel switch-list scroll-box">
      {/* A phone's two columns, in place of the table's own heads. */}
      <div className="switch-heads" aria-hidden="true">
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
            <th>Selected Profile</th>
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
          {isShow(row.kind) && (
            <span className="tone-info figure">
              {wholeNumber(row.parts)} of {wholeNumber(row.held_parts)} episodes
            </span>
          )}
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
            void onProfile(row, profileId).finally(() => setPicked(undefined));
          }}
        />
      </td>
    </TableRow>
  );
}
