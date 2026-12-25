// Browse beside a folder's field: the server's own folders in columns, to pick one instead of typing it.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonLink, ButtonPrimary, ButtonSecondary } from "./button";
import { Loading, toOperationError } from "./common";
import { folderAbove, folderIn, foldersTo, nearestFolder } from "./folder-path";
import { FolderIcon, OpensIcon } from "./icons";
import { Modal } from "./modal";
import { MoreOnScroll, usePagedList } from "./paged-list";
import type { FolderListOutput } from "./types";
import { capitalized, shownError } from "./words";

const PAGE = 100;

const read = (path: string, offset: number, limit: number) => call<FolderListOutput>("folder_list", { path, offset, limit });

/** A folder that cannot be read is there all the same: its column says why. */
const there = (path: string) =>
  read(path, 0, 1).then(
    () => true,
    (error: unknown) => !["not_found", "invalid_input"].includes(toOperationError(error).kind),
  );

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
  /** The lit folder; the top lights none. */
  const [at, setAt] = useState<string>();
  const [missing, setMissing] = useState(false);
  const [refused, setRefused] = useState<string>();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let closed = false;
    void nearestFolder(from, there).then((found) => {
      if (closed) return;
      setAt(found.path);
      setMissing(found.missing);
    });
    return () => {
      closed = true;
    };
  }, []);
  useEffect(() => {
    if (box.current) box.current.scrollLeft = box.current.scrollWidth;
  }, [at]);
  const open = (path: string) => {
    setAt(path);
    setMissing(false);
  };
  const folders = at === undefined ? [] : foldersTo(at);
  const above = at === undefined ? undefined : folderAbove(at);
  const lit = above === undefined ? undefined : at;
  return (
    <Modal label="Pick a folder" className="folder-dialog" busy={at === undefined} onClose={onClose}>
      <div className="dialog-head">
        <h2>Pick a folder</h2>
        {missing && <p className="tone-attention">No folder {from}</p>}
      </div>
      <div className="folder-at">
        <nav className="folder-crumbs" aria-label="Folder">
          {folders.slice(1).map((path) => {
            const name = path.slice(path.lastIndexOf("/") + 1);
            return <span key={path}>{path === at ? <b aria-current="true">{name}</b> : <ButtonLink onClick={() => open(path)}>{name}</ButtonLink>}</span>;
          })}
        </nav>
        {/* Drawn on a phone alone, where the columns before the last are not. */}
        <ButtonSecondary disabled={above === undefined} onClick={() => above && open(above)}>
          Up
        </ButtonSecondary>
      </div>
      <div className="folder-columns" ref={box}>
        {at === undefined && <Loading />}
        {folders.map((path, index) => (
          <FolderColumn key={path} path={path} lit={lit} through={folders[index + 1]} onOpen={open} onRefused={(refused) => setRefused((now) => (refused ? path : now === path ? undefined : now))} />
        ))}
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!lit || refused === lit} onClick={() => lit && onPick(lit)}>
          {lit ? `Use ${lit}` : "Use"}
        </ButtonPrimary>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}

/** The folders in `path`. `through` is the one of them that is lit, or on the way to it. */
function FolderColumn(props: { path: string; lit?: string; through?: string; onOpen: (path: string) => void; onRefused: (refused: boolean) => void }) {
  const { path, lit, through } = props;
  const box = useRef<HTMLDivElement>(null);
  const list = usePagedList<string, FolderListOutput>({
    key: `folder_list:${path}`,
    read: (offset, limit) => read(path, offset, limit),
    rereadOn: () => false,
    idOf: (name) => name,
    page: PAGE,
  });
  const why = list.last?.error ?? (list.items ? undefined : list.error?.message);
  const refused = why !== undefined;
  const drawn = list.items !== undefined;
  useEffect(() => props.onRefused(refused), [refused]);
  // A folder far down its column is in view when the dialog opens at it.
  useEffect(() => {
    const row = box.current?.querySelector<HTMLElement>('[aria-expanded="true"]');
    if (box.current && row) box.current.scrollTop = row.offsetTop - box.current.clientHeight / 2;
  }, [drawn]);
  return (
    <div className="folder-column" ref={box}>
      {list.items?.map((name) => {
        const own = folderIn(path, name);
        return (
          <button type="button" key={name} title={name} className="folder-row" aria-pressed={own === lit} aria-expanded={own === through} onClick={() => props.onOpen(own)}>
            <FolderIcon />
            <code>{name}</code>
            <OpensIcon />
          </button>
        );
      })}
      {refused && <p className="tone-error">{capitalized(shownError(why))}</p>}
      {list.items?.length === 0 && !refused && <p className="tone-info">No folders</p>}
      {!drawn && !refused && <Loading />}
      <MoreOnScroll list={list.scroll} root={box} />
    </div>
  );
}
