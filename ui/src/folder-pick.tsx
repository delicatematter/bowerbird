// Browse beside a folder's or a file's field: the server's own folders in columns, to pick one instead of typing it.
import { useEffect, useRef, useState } from "react";
import { call } from "./api";
import { ButtonLink, ButtonPrimary, ButtonSecondary } from "./button";
import { Loading, Retry, toOperationError } from "./common";
import { folderAbove, folderIn, foldersTo, nearestFolder } from "./folder-path";
import { capitalText, joinedText, shownError } from "./free-text";
import { FileIcon, FolderIcon, OpensIcon } from "./icons";
import { Modal } from "./modal";
import { MoreOnScroll, usePagedList } from "./paged-list";
import type { FolderListOutput } from "./types";
import { LOADING_FAILED } from "./words";

const PAGE = 100;

const read = (path: string, offset: number, limit: number, files = false) => call<FolderListOutput>("folder_list", { path, files, offset, limit });

/** A folder that cannot be read is there all the same: its column says why. */
const there = (path: string) =>
  read(path, 0, 1).then(
    () => true,
    (error: unknown) => !["not_found", "invalid_input"].includes(toOperationError(error).kind),
  );

/** `folder` is what the field holds, `label` the field's name. With `file`, what the file is, both are a file's. */
export function BrowseFolder({ folder, label, file, disabled, onPick }: { folder: string; label: string; file?: string; disabled?: boolean; onPick: (path: string) => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonSecondary label={`Browse, ${label}`} disabled={disabled} onClick={() => setOpen(true)}>
        Browse
      </ButtonSecondary>
      {open && (
        <FolderPick
          from={folder}
          file={file}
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

function FolderPick({ from, file, onPick, onClose }: { from: string; file?: string; onPick: (path: string) => void; onClose: () => void }) {
  /** The lit folder; the top lights none. */
  const [at, setAt] = useState<string>();
  /** The lit file, in the lit folder. */
  const [picked, setPicked] = useState<string>();
  const [missing, setMissing] = useState(false);
  const [refused, setRefused] = useState<string>();
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let closed = false;
    const start = file ? (folderAbove(from) ?? from) : from;
    void nearestFolder(start, there).then((found) => {
      if (closed) return;
      if (file && from && !found.missing) setPicked(from);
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
    setPicked(undefined);
    setMissing(false);
  };
  const folders = at === undefined ? [] : foldersTo(at);
  const above = at === undefined ? undefined : folderAbove(at);
  const lit = above === undefined ? undefined : at;
  const chosen = file ? picked : refused === lit ? undefined : lit;
  const title = file ? `Pick the ${file}` : "Pick a folder";
  const pickFile = file
    ? (path: string) => {
        setAt(folderAbove(path));
        setPicked(path);
        setMissing(false);
      }
    : undefined;
  return (
    <Modal label={title} className="folder-dialog" busy={at === undefined} onClose={onClose}>
      <div className="dialog-head">
        <h2>{title}</h2>
        {missing && <p className="tone-attention">No folder {file ? folderAbove(from) : from}</p>}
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
          <FolderColumn key={path} path={path} lit={picked ?? lit} through={folders[index + 1]} onOpen={open} onFile={pickFile} onRefused={(refused) => setRefused((now) => (refused ? path : now === path ? undefined : now))} />
        ))}
      </div>
      <div className="actions">
        <ButtonPrimary disabled={!chosen} onClick={() => chosen && onPick(chosen)}>
          {chosen ?? (file ? undefined : lit) ? `Use ${chosen ?? lit}` : "Use"}
        </ButtonPrimary>
        <ButtonSecondary onClick={onClose}>Cancel</ButtonSecondary>
      </div>
    </Modal>
  );
}

/** The folders in `path`, then with `onFile` its files. `through` is the folder that is lit, or on the way to it. */
function FolderColumn(props: { path: string; lit?: string; through?: string; onOpen: (path: string) => void; onFile?: (path: string) => void; onRefused: (refused: boolean) => void }) {
  const { path, lit, through, onFile } = props;
  const files = onFile !== undefined;
  const box = useRef<HTMLDivElement>(null);
  const list = usePagedList<string, FolderListOutput>({
    key: files ? `folder_list:files:${path}` : `folder_list:${path}`,
    read: (offset, limit) => read(path, offset, limit, files),
    rereadOn: () => false,
    idOf: (name) => name,
    page: PAGE,
  });
  const why = list.last?.error;
  const failed = list.items ? undefined : list.error;
  const refused = why != null || failed !== undefined;
  const unread = failed ?? list.scroll.error;
  const drawn = list.items !== undefined;
  const folders = list.last?.folders ?? Infinity;
  useEffect(() => props.onRefused(refused), [refused]);
  // A folder far down its column is in view when the dialog opens at it.
  useEffect(() => {
    const row = box.current?.querySelector<HTMLElement>('[aria-expanded="true"], [aria-pressed="true"]');
    if (box.current && row) box.current.scrollTop = row.offsetTop - box.current.clientHeight / 2;
  }, [drawn]);
  return (
    <div className="folder-column" ref={box}>
      {list.items?.map((name, index) => {
        const own = folderIn(path, name);
        return index >= folders ? (
          <button type="button" key={name} title={name} className="folder-row" aria-pressed={own === lit} onClick={() => onFile?.(own)}>
            <FileIcon />
            <code>{name}</code>
          </button>
        ) : (
          <button type="button" key={name} title={name} className="folder-row" aria-pressed={own === lit} aria-expanded={own === through} onClick={() => props.onOpen(own)}>
            <FolderIcon />
            <code>{name}</code>
            <OpensIcon />
          </button>
        );
      })}
      {why != null && <p className="tone-error">{capitalText(shownError(why))}</p>}
      {list.items?.length === 0 && !refused && <p className="tone-info">{files ? "No files" : "No folders"}</p>}
      {!drawn && !refused && <Loading />}
      {unread && <p className="tone-error">{joinedText([LOADING_FAILED, capitalText(shownError(unread.message))], " · ")}</p>}
      {failed && <div className="more-on-scroll"><Retry read={failed} /></div>}
      <MoreOnScroll list={list.scroll} root={box} plain />
    </div>
  );
}
