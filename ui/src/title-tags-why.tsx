// Where each Tag of a Title is from: an Automation, or a person.
import { useState } from "react";
import { ButtonSecondary } from "./button";
import { Modal } from "./modal";
import { TableRow } from "./table-row";
import type { TitleTag } from "./types";

export function WhyTags({ tags }: { tags: TitleTag[] }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonSecondary onClick={() => setOpen(true)}>Why these tags…</ButtonSecondary>
      {open && <WhyDialog tags={tags} onClose={() => setOpen(false)} />}
    </>
  );
}

const from = ({ origin }: TitleTag) => (origin === "removed" ? "Removed by hand" : origin === "added" ? "By hand" : "Automation");

export function WhyDialog({ tags, onClose }: { tags: TitleTag[]; onClose: () => void }) {
  // Those the Title no longer has first.
  const rows = [...tags.filter((tag) => !tag.shown), ...tags.filter((tag) => tag.shown)];
  return (
    <Modal label="Why these tags" className="why-tags" onClose={onClose}>
      <div className="dialog-head">
        <h2>Why these tags</h2>
      </div>
      <div className="dialog-scroll">
        <table className="stack">
          <thead>
            <TableRow rowStyle="head">
              <th>Tag</th>
              <th>From</th>
            </TableRow>
          </thead>
          <tbody>
            {rows.map((one) => (
              <TableRow key={one.tag} rowStyle={one.shown ? "plain" : "off"}>
                <td>
                  <span className="tag type-small">{one.shown ? one.tag : <s>{one.tag}</s>}</span>
                </td>
                <td data-label="From">{from(one)}</td>
              </TableRow>
            ))}
          </tbody>
        </table>
      </div>
      <div className="actions">
        <ButtonSecondary onClick={onClose}>Close</ButtonSecondary>
      </div>
    </Modal>
  );
}
