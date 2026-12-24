// Browse beside a Media path's folder field: the server's own folders, to pick one instead of typing it.
import { useRef, useState } from "react";
import { call, type OperationError } from "./api";
import { ButtonLink, ButtonPrimary, ButtonSecondary } from "./button";
import { Empty, ErrorBox, Loading, PathName } from "./common";
import { folderAbove, folderIn } from "./folder-path";
import { Modal } from "./modal";
import { MoreOnScroll, usePagedList } from "./paged-list";
import { TableRow } from "./table-row";
import type { FolderListOutput } from "./types";

const PAGE = 100;
const TOP = "/";

/** `folder` is what the field holds, `label` the field's name. */
export function BrowseFolder({ folder, label, disabled, onPick }: { folder: string; label: string; disabled?: boolean; onPick: (folder: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonSecondary label={`Browse, ${label}`} disabled={disabled} onClick={() => setOpen(true)}>
        Browse
      </ButtonSecondary>
      {open && (
        <FolderPick
          from={folder}
          onClose={() => setOpen(false)}
          onPick={(picked) => {
            onPick(picked);
            setOpen(false);
          }}
        />
      )}
    </>
  );
}

function FolderPick({ from, onPick, onClose }: { from: string; onPick: (folder: string) => void; onClose: () => void }) {
  const [at, setAt] = useState(from || TOP);
  const box = useRef<HTMLDivElement>(null);
  const read = (path: string, offset: number, limit: number) => call<FolderListOutput>("folder_list", { path, offset, limit });
  const list = usePagedList<string, FolderListOutput>({
    key: `folder_list:${at}`,
    // What the field holds may be no folder: the top opens in its place.
    read: (offset, limit) => read(at, offset, limit).catch((error: unknown) => {
      if (at !== from) throw error;
      return read(TOP, offset, limit);
    }),
    rereadOn: () => false,
    idOf: (name) => name,
    page: PAGE,
  });
  const here = list.last?.path ?? at;
  const above = folderAbove(here);
  const refused: OperationError | undefined = list.last?.error ? { kind: "forbidden", message: list.last.error } : list.items ? undefined : list.error;
  return (
    <Modal label="Pick a folder" busy={list.loading} onClose={onClose}>
      <div className="dialog-head">
        <h2>Pick a folder</h2>
      </div>
      <div className="folder-at">
        <PathName path={here} />
        <ButtonSecondary disabled={above === undefined} onClick={() => above && setAt(above)}>
          Up
        </ButtonSecondary>
      </div>
      <div className="folder-list" ref={box} key={here}>
        {list.items && list.items.length > 0 && (
          <table>
            <tbody>
              {list.items.map((name) => (
                <TableRow key={name} rowStyle="plain" opens={() => setAt(folderIn(here, name))}>
                  <td>
                    <ButtonLink onClick={() => setAt(folderIn(here, name))}>
                      <code>{name}</code>
                    </ButtonLink>
                  </td>
                </TableRow>
              ))}
            </tbody>
          </table>
        )}
        {refused && <ErrorBox error={refused} />}
        {list.items?.length === 0 && !refused && <Empty title="No folders" />}
        {!list.items && !refused && <Loading />}
        <MoreOnScroll list={list.scroll} root={box} />
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!list.last || !!refused} onClick={() => onPick(here)}>
          Choose
        </ButtonPrimary>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}
