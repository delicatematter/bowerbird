// Preview on a Title's page: what Save will do by `title_update`'s plan, and nothing it will not.
import type { ReactNode } from "react";
import { ConfirmDialog } from "./confirm";
import { PathName, ReleaseName } from "./common";
import { HitAndRuns } from "./hit-and-runs";
import { Progress } from "./progress";
import { TableRow } from "./table-row";
import { searchLine, type SettingChange, type tagsMarked } from "./title-draft";
import type { TitleUpdateOutput } from "./types";
import { DOWNLOAD_LINE, OTHER_DISK, PREVIEW_WORDS, REMOVED_ONCE_REPLACED, RULED_OUT_LABEL, SAME_DISK, countOf, sizeLabel } from "./words";

const filesOf = ({ files, bytes }: { files: number; bytes: number }) => `${countOf(files, "file")}, ${sizeLabel(bytes)}`;

type PreviewedSave = Pick<TitleUpdateOutput, "search" | "move" | "deleted" | "canceled" | "ruled_out" | "release_names"> & { title: Pick<TitleUpdateOutput["title"], "name" | "year"> };

type Props = {
  /** What Save will do; without it, or `refused`, it is still calculating. */
  plan?: PreviewedSave;
  /** Which edits the server would refuse, and why. Nothing is sent then. */
  refused?: [name: string, why: string][];
  settings: SettingChange[];
  /** The draft deletes files: names the button until the plan does. */
  deletes?: boolean;
  /** The Download line as the draft words it. */
  looks?: string;
  /** The one file a film's move takes, under both folders. */
  film?: string;
  /** The move goes to another disk. */
  copies?: boolean;
  onSave: () => void;
  onCancel: () => void;
};

export function TitlePreviewDialog(props: Props) {
  const { plan, refused, onSave, onCancel } = props;
  const deletes = plan ? plan.deleted.length > 0 : !!props.deletes;
  return (
    <ConfirmDialog
      title={PREVIEW_WORDS.title}
      className="title-preview"
      busy={!plan && !refused}
      action={refused ? undefined : deletes ? "Save and delete" : "Save"}
      harmless={!deletes}
      cancel={refused && "Back to changes"}
      onConfirm={onSave}
      onClose={onCancel}
    >
      <div className="dialog-scroll">
        {refused ? (
          <Section name="Not saved" deletes>
            {refused.map(([name, why]) => (
              <p key={name}>
                {name}: {why}
              </p>
            ))}
          </Section>
        ) : plan ? (
          <Planned {...props} plan={plan} />
        ) : (
          <Progress style="film" label={PREVIEW_WORDS.calculating} />
        )}
      </div>
    </ConfirmDialog>
  );
}

function Planned({ plan, settings, looks, film, copies }: Props & { plan: PreviewedSave }) {
  const { move, deleted, canceled, ruled_out: ruledOut, release_names: releases } = plan;
  const searches = searchLine(plan);
  const at = (folder: string) => (film ? `${folder}/${film}` : folder);
  return (
    <>
      {searches && <Section name="Searches">{searches}</Section>}
      {looks && <Section name={DOWNLOAD_LINE}>{looks}</Section>}
      {releases.length > 0 && (
        <Section name="Downloads" figure={countOf(releases.length, "Release")}>
          {releases.map((name) => (
            <ReleaseName key={name} name={name} />
          ))}
        </Section>
      )}
      {move && (
        <Section name="Moves" figure={filesOf(move)}>
          <dl>
            <dt>From</dt>
            <dd>
              <PathName path={at(move.from_folder)} />
            </dd>
            <dt>To</dt>
            <dd>
              <PathName path={at(move.to_folder)} />
            </dd>
          </dl>
          <p className="type-small">{copies ? OTHER_DISK : SAME_DISK}</p>
        </Section>
      )}
      {deleted.length > 0 && (
        <Section
          name="Permanently deletes"
          figure={filesOf({ files: deleted.reduce((sum, one) => sum + one.files, 0), bytes: deleted.reduce((sum, one) => sum + one.bytes, 0) })}
          deletes
        >
          {deleted.map(({ season, folder }) => (
            <PathName key={season} path={folder} />
          ))}
        </Section>
      )}
      {canceled.length > 0 && (
        <Section name="Stops" figure={countOf(canceled.length, "download")}>
          {canceled.map((job) => job.release_name && <ReleaseName key={job.job_id} name={job.release_name} />)}
          <HitAndRuns lines={canceled.flatMap((job) => job.hit_and_run ?? [])} />
        </Section>
      )}
      {ruledOut.length > 0 && (
        <Section name={RULED_OUT_LABEL} figure={countOf(ruledOut.length, "download")}>
          {ruledOut.map((job) => job.release_name && <ReleaseName key={job.job_id} name={job.release_name} />)}
          <p className="type-small">{REMOVED_ONCE_REPLACED}</p>
        </Section>
      )}
      {settings.length > 0 && (
        <Section name="Settings" figure={`${settings.length} changed`}>
          <Settings rows={settings} />
        </Section>
      )}
    </>
  );
}

function Section({ name, figure, deletes, children }: { name: string; figure?: string; deletes?: boolean; children: ReactNode }) {
  return (
    <section>
      <h3 className={deletes ? "tone-error" : undefined}>
        {name}
        {figure && <span>{figure}</span>}
      </h3>
      {children}
    </section>
  );
}

function Settings({ rows }: { rows: SettingChange[] }) {
  return (
    <table>
      <thead>
        <TableRow rowStyle="head">
          <th>Setting</th>
          <th>Value</th>
        </TableRow>
      </thead>
      <tbody>
        {rows.map((row) => (
          <TableRow rowStyle="plain" key={row.name}>
            <td>{row.name}</td>
            <td>
              {"tags" in row ? (
                <TagLine {...row.tags} />
              ) : (
                <span className="tone-pending">
                  <s>{row.now}</s> {row.after}
                </span>
              )}
            </td>
          </TableRow>
        ))}
      </tbody>
    </table>
  );
}

/** A Title's Tags as a save changes them: those that come marked, then those that stay, then those that go struck. */
const TagLine = ({ removed, added, kept }: ReturnType<typeof tagsMarked>) => (
  <span className="media-line">
    {added.map((tag) => (
      <span key={tag} className="tag type-small edited">
        {tag}
      </span>
    ))}
    {kept.map((tag) => (
      <span key={tag} className="tag type-small">
        {tag}
      </span>
    ))}
    {removed.map((tag) => (
      <span key={tag} className="tag type-small edited">
        <s>{tag}</s>
      </span>
    ))}
  </span>
);
