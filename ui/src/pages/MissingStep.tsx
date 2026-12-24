// Setup's Missing step: what a Tracker added next is searched for, beside what Radarr and Sonarr miss. It holds nothing up.
import { Fragment, useState } from "react";
import { MetadataLine } from "../attribution";
import { ButtonPrimary, ButtonSecondary } from "../button";
import { ColumnTable, Th, type Columns } from "../columns";
import { ErrorBox, Loading, useLoad, useMediaPaths } from "../common";
import { Link } from "../router";
import { missingHere, muchMore } from "../setup-arr";
import { TableRow } from "../table-row";
import type { MediaPathCompared, OnlyHere } from "../types";
import { addressOf } from "../wants-filter";
import { countOf, nameAndYear } from "../words";
import { importRunChanged, loadImport } from "./ArrStep";

const COLUMNS: Columns = { name: "setup-missing", widths: [null, "170px", "230px", "170px"] };
const ALONE: Columns = { name: "setup-missing-alone", widths: [null, "170px"] };
const NOT_MATCHED_WANTS = addressOf({ name: "", shown: "not_matched", sort: "state" });
const CAUSE: Record<OnlyHere, string> = { not_found: "Not on disk", not_theirs: "Imported from disk" };

const whole = (n: number) => n.toLocaleString("en-US");

function Counts({ missing, there, read, strong }: { missing: number; there: number; read: boolean; strong?: boolean }) {
  const more = missing - there;
  return (
    <>
      <td className="num" data-label="Missing">
        {strong ? <b>{whole(missing)}</b> : whole(missing)}
      </td>
      {read && (
        <>
          <td className="num" data-label="Missing in Radarr and Sonarr">
            {whole(there)}
          </td>
          <td className={`num ${muchMore(missing, there) ? "tone-attention" : "tone-info"}`} data-label="Difference">
            {more > 0 ? `+${whole(more)}` : "0"}
          </td>
        </>
      )}
    </>
  );
}

function OnlyHereTable({ row }: { row: MediaPathCompared }) {
  return (
    <>
      <table className="stack">
        <thead>
          <TableRow rowStyle="head">
            <th>Title</th>
            <th>Only missing here</th>
            <th>Reason</th>
            <th>Path</th>
          </TableRow>
        </thead>
        <tbody>
          {row.only_here.map((one) => (
            <TableRow key={one.title_id + one.cause} rowStyle="plain">
              <td>{nameAndYear(one.name, one.year)}</td>
              <td data-label="Only missing here">{countOf(one.parts, one.kind === "film" ? "film" : "episode")}</td>
              <td data-label="Reason">{CAUSE[one.cause]}</td>
              <td data-label="Path">{one.path && <code>{one.path}</code>}</td>
            </TableRow>
          ))}
        </tbody>
      </table>
      {row.only_here_titles > row.only_here.length && <p className="tone-info">{whole(row.only_here_titles - row.only_here.length)} more</p>}
    </>
  );
}

export function MissingStep({ onNext, onStep }: { onNext: () => void; onStep: (step: "paths" | "arr") => void }) {
  const media = useMediaPaths();
  // A Want matched, a file found or a scan ended moves the counts.
  const run = useLoad("import_get", loadImport, (change) => change.kind === "event" || importRunChanged(change));
  const [open, setOpen] = useState<string>();
  if (media.status === "failed") return <ErrorBox error={media.error} />;
  if (run.status === "failed") return <ErrorBox error={run.error} />;
  if (media.status !== "ready" || run.status !== "ready") return <Loading />;
  const { compared } = run.value;
  if (run.value.running || media.value.media_paths.some((one) => one.scanning)) return <Loading />;
  const read = compared?.read ?? false;
  const { missing, there, notFound } = compared ? missingHere(compared) : { missing: 0, there: 0, notFound: 0 };
  return (
    <>
      <ColumnTable columns={read ? COLUMNS : ALONE} className="stack import-table">
        <thead>
          <TableRow rowStyle="head">
            <th>Media path</th>
            <Th tip="setup.missing" className="num">
              Missing
            </Th>
            {read && <th className="num">Missing in Radarr and Sonarr</th>}
            {read && (
              <Th tip="setup.difference" className="num">
                Difference
              </Th>
            )}
          </TableRow>
        </thead>
        <tbody>
          <TableRow rowStyle="plain">
            <td>
              <b>Everything</b>
            </td>
            <Counts missing={missing} there={there} read={read} strong />
          </TableRow>
          {compared?.media_paths.map((row) => {
            const id = row.media_path_id ?? "";
            const name = row.media_path_id ?? "Outside every Media path";
            return (
              <Fragment key={id}>
                <TableRow rowStyle="plain" opens={row.only_here.length > 0}>
                  <td>
                    {row.only_here.length > 0 ? (
                      <button type="button" className="season-open" aria-expanded={open === id} onClick={() => setOpen(open === id ? undefined : id)}>
                        <span className="chevron" aria-hidden="true" />
                        <span>{name}</span>
                      </button>
                    ) : (
                      name
                    )}
                  </td>
                  <Counts missing={row.missing} there={row.missing_there} read={read} />
                </TableRow>
                {open === id && row.only_here.length > 0 && (
                  <TableRow rowStyle="more">
                    <td colSpan={4}>
                      <OnlyHereTable row={row} />
                    </td>
                  </TableRow>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </ColumnTable>
      {notFound > 0 && <p className="trouble">Radarr and Sonarr have {countOf(notFound, "file")} not found here</p>}
      {!!compared?.not_matched && (
        <p>
          <Link to={NOT_MATCHED_WANTS}>{countOf(compared.not_matched, "Want")} not looked up yet</Link>
        </p>
      )}
      <p className="actions">
        <ButtonPrimary onClick={onNext}>Next</ButtonPrimary>
        <ButtonSecondary onClick={() => onStep("paths")}>Media paths</ButtonSecondary>
        {read && <ButtonSecondary onClick={() => onStep("arr")}>Radarr and Sonarr</ButtonSecondary>}
      </p>
      {compared?.media_paths.some((row) => row.only_here.length > 0) && <MetadataLine />}
    </>
  );
}
