// Why a Title has the Tags it has: the rules that gave or removed each, or a person.
import { Fragment, useState } from "react";
import { ButtonSecondary } from "./button";
import { ErrorBox, Loading } from "./common";
import { Modal } from "./modal";
import { Link } from "./router";
import { TableRow } from "./table-row";
import { whyRows, type Why } from "./tag-rules";
import type { TitleTag } from "./types";
import { ruleSetPage, useRuleSets } from "./pages/TagRules";

export function WhyTags({ tags }: { tags: TitleTag[] }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonSecondary onClick={() => setOpen(true)}>Why these Tags…</ButtonSecondary>
      {open && <WhyDialog tags={tags} onClose={() => setOpen(false)} />}
    </>
  );
}

const DID: Record<Why["did"], string> = { given: "", added: "Added by ", removed: "Removed by " };

export function WhyDialog({ tags, onClose }: { tags: TitleTag[]; onClose: () => void }) {
  const sets = useRuleSets();
  // A set that is gone has none.
  const nameOf = (id: string) => (sets.status === "ready" ? sets.value.find((one) => one.id === id)?.set.name : "");
  return (
    <Modal label="Why these Tags" className="why-tags" onClose={onClose}>
      <div className="dialog-head">
        <h2>Why these Tags</h2>
      </div>
      <div className="dialog-scroll">
        {sets.status === "failed" && <ErrorBox error={sets.error} />}
        {sets.status === "loading" ? (
          <Loading />
        ) : (
          <table className="stack">
            <thead>
              <TableRow rowStyle="head">
                <th>Tag</th>
                <th>From</th>
                <th>Rule</th>
              </TableRow>
            </thead>
            <tbody>
              {whyRows(tags).map(({ tag, shown, why }) => (
                <TableRow key={tag} rowStyle={shown ? "plain" : "off"}>
                  <td>
                    <span className="tag type-small">{shown ? tag : <s>{tag}</s>}</span>
                  </td>
                  <td data-label="From">
                    <span className="rule-lines">
                      {why.map(({ did, by }, at) => (
                        <span key={at}>
                          {by ? (
                            <>
                              {DID[did]}
                              <SetName id={by.rule_set} name={nameOf(by.rule_set)} />
                            </>
                          ) : (
                            `${DID[did]}hand`
                          )}
                        </span>
                      ))}
                    </span>
                  </td>
                  <td data-label="Rule">
                    <span className="rule-lines">
                      {why.map(({ by }, at) => (
                        <Fragment key={at}>{by ? <span>{by.rule}</span> : <span aria-hidden="true">&nbsp;</span>}</Fragment>
                      ))}
                    </span>
                  </td>
                </TableRow>
              ))}
            </tbody>
          </table>
        )}
      </div>
      <div className="actions">
        <ButtonSecondary onClick={onClose}>Close</ButtonSecondary>
      </div>
    </Modal>
  );
}

const SetName = ({ id, name }: { id: string; name?: string }) => (name === undefined ? <>a deleted rule set</> : <Link to={ruleSetPage(id)}>{name}</Link>);
