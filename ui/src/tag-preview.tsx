// What a save of Tag rules does to the Titles there are, asked before it is saved (BEHAVIORS 5.50).
import { useEffect, useRef, useState } from "react";
import { ButtonPrimary, ButtonSecondary } from "./button";
import { Checkbox } from "./checkbox";
import { ColumnTable, Th, type Columns } from "./columns";
import { ErrorBox, KindMark, toOperationError } from "./common";
import { Help } from "./help";
import { leastWait } from "./least-wait";
import { Modal } from "./modal";
import { MoreOnScroll } from "./paged-list";
import { Progress } from "./progress";
import { Segment, Segmented } from "./segmented";
import { refusedFields, saveSettings } from "./settings-save";
import { TableRow } from "./table-row";
import { moveLabel, moves, previewOrder, shifts, tagsMarked } from "./tag-rules";
import type { OperationError, SaveFieldError, SettingsSaveInput, SettingsSaveOutput, TagChange } from "./types";
import { PREVIEW_WORDS } from "./words";

/** How a person goes on: the Tags of every Title now, or of new Titles alone. */
export type TagSave = { all: boolean; move: boolean };

/** `refused`: the save would be refused, and why at each field. */
export type TagAnswer = { go?: TagSave; refused?: SaveFieldError[] };

type Asked = { plan?: SettingsSaveOutput; error?: OperationError; onlyAll: boolean; answer: (answer: TagAnswer) => void };

/** `ask` opens the Preview of a save and answers with the choice; `dialog` is what the page draws. */
export function useTagPreview() {
  const [asked, setAsked] = useState<Asked>();
  /** `onlyAll`: nothing is edited, so there is nothing to save for new Titles only. */
  const ask = (input: SettingsSaveInput, onlyAll = false): Promise<TagAnswer> =>
    new Promise((resolve) => {
      let answered = false;
      const answer = (given: TagAnswer) => {
        answered = true;
        setAsked(undefined);
        resolve(given);
      };
      const show = (known: Pick<Asked, "plan" | "error">) => !answered && setAsked({ ...known, onlyAll, answer });
      show({});
      leastWait(saveSettings({ ...input, plan: true, retag: true, move_titles: true })).then(
        (plan) => show({ plan }),
        (thrown: unknown) => {
          const refused = refusedFields(thrown);
          if (refused.length === 0) show({ error: toOperationError(thrown) });
          else if (!answered) answer({ refused });
        },
      );
    });
  const dialog = asked && <TagPreviewDialog changes={asked.plan && (asked.plan.tag_changes ?? [])} error={asked.error} onlyAll={asked.onlyAll} onSave={(go) => asked.answer({ go })} onCancel={() => asked.answer({})} />;
  return { ask, dialog };
}

/** What a choice of the Preview adds to the save. */
export const saveOf = ({ all, move }: TagSave): Pick<SettingsSaveInput, "retag" | "move_titles"> => (all ? { retag: true, move_titles: move } : {});

const COLUMNS: Columns = { name: "tag-changes", widths: ["380px", null, "216px"], narrow: ["220px", null, "170px"] };
/** Rows drawn at once; the rest follow as the list is scrolled. */
const PAGE = 100;

/** The dialog alone; without `changes` it is still calculating. */
export function TagPreviewDialog(props: { changes?: TagChange[]; error?: OperationError; onlyAll?: boolean; onSave: (go: TagSave) => void; onCancel: () => void }) {
  const { changes, error, onlyAll, onSave, onCancel } = props;
  const [onlyShifts, setOnlyShifts] = useState(false);
  const [moving, setMoving] = useState(false);
  const [drawn, setDrawn] = useState(PAGE);
  const scroll = useRef<HTMLDivElement>(null);
  const shifted = (changes ?? []).filter(shifts).length;
  const moved = (changes ?? []).filter(moves).length;
  const rows = previewOrder(changes ?? [], { onlyShifts, moving });
  // What moves was just brought to the top.
  useEffect(() => {
    if (moving) scroll.current?.scrollTo({ top: 0 });
  }, [moving]);
  return (
    <Modal label={PREVIEW_WORDS.title} className="tag-preview" busy={!changes && !error} onClose={onCancel}>
      <div className="dialog-head">
        <h2>{PREVIEW_WORDS.title}</h2>
      </div>
      <div className="tag-preview-tools">
        {changes && changes.length > 0 && (
          <Segmented label="Titles" radio>
            <Segment on={!onlyShifts} count={changes.length} onClick={() => setOnlyShifts(false)}>
              All
            </Segment>
            <Segment on={onlyShifts} count={shifted} onClick={() => setOnlyShifts(true)}>
              Media path changes
            </Segment>
          </Segmented>
        )}
        {moved > 0 && (
          <span className="tag-preview-move">
            <Checkbox type="switch" on={moving} label={moveLabel(moved)} onChange={setMoving} />
            {moveLabel(moved)}
            <Help tip="tag_rules.move" about={moveLabel(moved)} />
          </span>
        )}
      </div>
      <div className="dialog-scroll" ref={scroll}>
        {error ? (
          <ErrorBox error={error} />
        ) : !changes ? (
          <Progress style="film" label={PREVIEW_WORDS.calculating} />
        ) : changes.length === 0 ? (
          <p>{PREVIEW_WORDS.no_tags}</p>
        ) : (
          <>
            <ColumnTable columns={COLUMNS} className="stack">
              <thead>
                <TableRow rowStyle="head">
                  <th>Title</th>
                  <th>Tags</th>
                  <Th tip="tag_rules.media_path">Media path</Th>
                </TableRow>
              </thead>
              <tbody>
                {rows.slice(0, drawn).map((one) => (
                  <ChangeRow key={one.title_id} one={one} moving={moving && moves(one)} />
                ))}
              </tbody>
            </ColumnTable>
            <MoreOnScroll root={scroll} list={{ count: Math.min(drawn, rows.length), left: Math.max(0, rows.length - drawn), loading: false, more: () => setDrawn(drawn + PAGE) }} />
          </>
        )}
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!changes} onClick={() => onSave({ all: true, move: moving })}>
          Save for all Titles
        </ButtonPrimary>
        {!onlyAll && (
          <span className="tag-preview-new">
            <ButtonSecondary disabled={!changes} onClick={() => onSave({ all: false, move: false })}>
              Save for new Titles only
            </ButtonSecondary>
            <Help tip="tag_rules.new_only" about="Save for new Titles only" />
          </span>
        )}
        <ButtonSecondary onClick={onCancel}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}

function ChangeRow({ one, moving }: { one: TagChange; moving: boolean }) {
  return (
    <TableRow rowStyle={moving ? "current" : "plain"} data-title={one.title_id}>
      <td>
        <span className="tag-preview-title">
          <KindMark kind={one.kind} />
          <span>
            {one.name}
            {one.year != null && <span className="tone-info"> ({one.year})</span>}
          </span>
        </span>
      </td>
      <td data-label="Tags">
        <TagLine {...tagsMarked(one)} />
      </td>
      <td data-label="Media path">
        <Shift one={one} />
      </td>
    </TableRow>
  );
}

/** A Title's Tags as a save changes them: those that come marked, then those that stay, then those that go struck. */
export const TagLine = ({ removed, added, kept }: ReturnType<typeof tagsMarked>) => (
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

function Shift({ one }: { one: TagChange }) {
  const { from, to, refused } = one.media_path;
  if (!shifts(one)) return <span className="tone-info">{to ?? from}</span>;
  return (
    <span>
      <span className="tone-pending">
        {from && <s>{from}</s>} {to}
      </span>
      {refused && <span className="cell-note">{refused}</span>}
    </span>
  );
}
