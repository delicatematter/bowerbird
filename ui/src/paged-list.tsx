// Every list read a page at a time loads its next page by itself near its end.
import { type ReactNode, type RefObject, useEffect, useId, useMemo, useRef, useState } from "react";
import { MAX_PAGE, type OperationError } from "./api";
import { ErrorBox, type FailedRead, Retry, remember, remembered, rereader, toOperationError } from "./common";
import { FieldError } from "./fields";
import type { LiveMessage } from "./live";
import { onChange } from "./live";
import { redirect, useLocation } from "./router";

/** One page of a list operation's answer. */
export type Paged<T> = { items: T[]; total: number };

/** What `MoreOnScroll` needs of a list. */
export type MoreList = {
  /** How many are shown. */
  count: number;
  /** How many are left to read. */
  left: number;
  loading: boolean;
  /** `retrying`: `more` runs again, and the error stays until it is done. */
  error?: OperationError & Pick<FailedRead, "retrying">;
  more: () => void;
};

/** `ended`: a page brought nothing new, so the list is read to its end whatever `total` says. */
type Read<T, P> = { items: T[]; last: P; ended?: boolean };

/**
 * Reads the first page, then one more at each `more`, appending. A change `rereadOn` takes,
 * or a reload, re-reads every item shown from the top, so a new one lands in its place and
 * one gone leaves. Remembered by `key`, so Back to the list draws what was read at once.
 */
export function usePagedList<T, P extends Paged<T>>(options: {
  key: string;
  read: (offset: number, limit: number) => Promise<P>;
  rereadOn: (change: LiveMessage, items: T[]) => boolean;
  idOf: (item: T) => string;
  page: number;
}) {
  const { key, page } = options;
  const cacheKey = `paged:${key}`;
  const held = useRef<{ key: string; list?: Read<T, P> }>({ key, list: remembered(cacheKey) });
  if (held.current.key !== key) held.current = { key, list: remembered(cacheKey) };
  const [, redraw] = useState(0);
  const [loading, setLoading] = useState(held.current.list === undefined);
  const [error, setError] = useState<FailedRead>();
  const [moreError, setMoreError] = useState<MoreList["error"]>();
  const latest = useRef(options);
  latest.current = options;
  // Bumped by a new key and by `more`, so an answer for what was shown before is dropped.
  const generation = useRef(0);
  const reading = useRef(false);

  const keep = (next: Read<T, P>) => {
    held.current = { key, list: next };
    remember(cacheKey, next);
    redraw((n) => n + 1);
  };

  const reread = (started: number) => {
    const shown = held.current.list?.items.length ?? 0;
    const limit = Math.min(Math.max(shown, page), MAX_PAGE);
    return latest.current.read(0, limit).then(
      (fresh) => {
        if (generation.current !== started) return;
        // Keep what lies past MAX_PAGE; a short answer means the list ended, so no stale tail.
        const tail = fresh.items.length === limit ? (held.current.list?.items ?? []).slice(limit) : [];
        keep({ items: unique([...fresh.items, ...tail], latest.current.idOf), last: fresh });
        setError(undefined);
        setMoreError(undefined);
      },
      (e: unknown) => {
        if (generation.current === started) setError({ ...toOperationError(e), retry: load });
      },
    );
  };
  const load = () => {
    const started = generation.current;
    setError((shown) => shown && { ...shown, retrying: true });
    void reread(started).finally(() => generation.current === started && setLoading(false));
  };

  useEffect(() => {
    generation.current++;
    reading.current = false;
    setLoading(held.current.list === undefined);
    setError(undefined);
    setMoreError(undefined);
    load();
    const later = rereader(() => void reread(generation.current));
    const off = onChange((change) => {
      const items = held.current.list?.items;
      if (items && (change.kind === "reload" || latest.current.rereadOn(change, items))) later.soon(change.kind === "nudge" ? 1000 : undefined);
    });
    return () => {
      later.stop();
      off();
    };
  }, [key]);

  const list = held.current.list;
  const total = list?.last.total;
  const count = list?.items.length ?? 0;
  const more = () => {
    if (!list || list.ended || reading.current || total === undefined || count >= total) return;
    const started = ++generation.current;
    reading.current = true;
    setLoading(true);
    setMoreError(retrying);
    latest.current
      .read(count, page)
      .then((next) => {
        if (generation.current !== started) return;
        const before = held.current.list?.items ?? [];
        const items = unique([...before, ...next.items], latest.current.idOf);
        keep({ items, last: next, ended: items.length === before.length });
        setMoreError(undefined);
      })
      .catch((e: unknown) => generation.current === started && setMoreError(toOperationError(e)))
      .finally(() => {
        if (generation.current !== started) return;
        reading.current = false;
        setLoading(false);
      });
  };
  return {
    items: list?.items,
    /** The newest answer, for what the operation serves beside its items. */
    last: list?.last,
    total,
    loading,
    /** Of the first page or a re-read; the next page's is `scroll`'s. */
    error,
    more,
    /** For `MoreOnScroll`. */
    scroll: {
      count,
      left: total === undefined || list?.ended ? 0 : Math.max(0, total - count),
      loading,
      error: moreError,
      more,
    } satisfies MoreList,
  };
}

/** A list moves while it is read: an item seen on an earlier page keeps its place. */
function unique<T>(items: T[], idOf: (item: T) => string): T[] {
  const seen = new Set<string>();
  return items.filter((item) => {
    const id = idOf(item);
    if (seen.has(id)) return false;
    seen.add(id);
    return true;
  });
}

/** How far below the window the end of a list is when its next page is asked for. */
const AHEAD = "0px 0px 800px 0px";

/** A failed next page's error while `more` runs again. */
export const retrying = (shown: MoreList["error"]) => shown && { ...shown, retrying: true };

/**
 * At the end of a list: asks for the next page as it nears the window, or the end of `root`
 * for a list in its own box, shows a small sign while it loads, and nothing once the list is
 * whole. A failed read shows its error there and waits for Retry; `plain`: without the box.
 */
export function MoreOnScroll({ list, root, plain }: { list: MoreList; root?: RefObject<HTMLElement | null>; plain?: boolean }) {
  const sign = useRef<HTMLDivElement>(null);
  const more = useRef(list.more);
  more.current = list.more;
  const waiting = list.left > 0 && !list.loading && !list.error;
  useEffect(() => {
    const element = sign.current;
    if (!element || !waiting) return;
    // A new observer after each page reports at once, so a page too short to scroll reads on.
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) more.current();
      },
      { root: root?.current ?? null, rootMargin: AHEAD },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [waiting, list.count]);
  const failed = useMemo(() => list.error && { ...list.error, retry: () => more.current() }, [list.error]);
  if (list.left === 0) return null;
  return (
    <div ref={sign} className="more-on-scroll" aria-busy={list.loading}>
      {list.loading && !list.error && <span className="loading">Loading…</span>}
      {list.error && (plain ? <Retry read={{ retry: list.more, retrying: list.error.retrying }} /> : failed && <ErrorBox error={failed} />)}
    </div>
  );
}

/**
 * A list with another below it: it scrolls in its own box and grows only as that box is
 * scrolled, so the list below stays in reach.
 */
export function ScrollBox({ list, children }: { list: MoreList; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  return (
    <div ref={box} className="scroll-box">
      {children}
      <MoreOnScroll list={list} root={box} />
    </div>
  );
}

/** How long typing rests before a text filter applies, so not every keystroke is a request. */
const PAUSE = 250;

/**
 * Every typed filter's one rule. The box keeps what is typed. The filter follows once the text
 * reads as a value: after a pause, or at once on Enter or when the box is emptied. Text judged
 * to read as none takes the box's filter off, and `takes` shows under the box, so the box and
 * the chips agree. A change from elsewhere (a chip, Clear, Back) shows in the box.
 */
export function TextFilter(props: {
  label: string;
  /** Shown while empty, in place of `label`. */
  placeholder?: string;
  /** The applied filter, as `read` writes it. */
  value: string;
  onChange: (value: string) => void;
  /** Offered under the box for what is typed so far. */
  suggest?: (typed: string) => string[];
} & (
  | { read?: never; takes?: never }
  | {
      /** The value the text reads as, or undefined for none. Default: the text trimmed. */
      read: (text: string) => string | undefined;
      /** What the box takes, shown under it for text that reads as none. */
      takes: string;
    }
)) {
  const { value } = props;
  const [typed, setTyped] = useState(value);
  // The text last judged: a refusal shows for it alone, not at every key on the way to a value.
  const [judged, setJudged] = useState<string>();
  // The value the box last showed or applied: the address coming back with it keeps the typing.
  const applied = useRef(value);
  useEffect(() => {
    if (value === applied.current) return;
    applied.current = value;
    setTyped(value);
  }, [value]);
  const latest = useRef(props);
  latest.current = props;
  const readOf = (text: string) => (latest.current.read ? latest.current.read(text) : text.trim());
  const apply = (text: string) => {
    setJudged(text);
    const next = readOf(text) ?? "";
    if (next === latest.current.value) return;
    applied.current = next;
    latest.current.onChange(next);
  };
  useEffect(() => {
    if (typed.trim() === "") return apply(typed);
    const timer = setTimeout(() => apply(typed), PAUSE);
    return () => clearTimeout(timer);
  }, [typed]);
  const list = useId();
  const offered = props.suggest?.(typed) ?? [];
  const refused = judged === typed && readOf(typed) === undefined;
  return (
    <span className="text-filter">
      <input
        type="search"
        aria-label={props.label}
        placeholder={props.placeholder ?? props.label}
        list={props.suggest ? list : undefined}
        value={typed}
        aria-invalid={refused || undefined}
        onChange={(event) => setTyped(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter") return;
          event.preventDefault();
          apply(typed);
        }}
      />
      {props.suggest && (
        <datalist id={list}>
          {offered.map((option) => (
            <option key={option} value={option} />
          ))}
        </datalist>
      )}
      {refused && <FieldError>{props.takes}</FieldError>}
    </span>
  );
}

/** One active filter: what it shows, and how to take it off. */
export type Chip = { key: string; label: string; remove: () => void };

/**
 * The active filters, each removable in one click, and Clear filters for two or more. Leave
 * `clear` out while the list is empty: `NoMatches` then holds the page's one Clear filters.
 */
export function FilterChips({ chips, clear }: { chips: Chip[]; clear?: () => void }) {
  if (chips.length === 0) return null;
  return (
    <div className="filter-chips" role="group" aria-label="Filters">
      {chips.map((chip) => (
        <span key={chip.key} className="tag">
          {chip.label}
          <button type="button" className="link" aria-label={`Remove ${chip.label}`} onClick={chip.remove}>
            ×
          </button>
        </span>
      ))}
      {clear && chips.length > 1 && (
        <button type="button" className="link" onClick={clear}>
          Clear filters
        </button>
      )}
    </div>
  );
}

/** A list filter or sort of a few fixed options. */
export function Choice<V extends string>(props: {
  label: string;
  value: V;
  options: { label: string; value: V }[];
  onChange: (value: V) => void;
}) {
  return (
    <select aria-label={props.label} value={props.value} onChange={(event) => props.onChange(event.target.value as V)}>
      {props.options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </select>
  );
}

/** The page's two long lists, one at a time (rule 35): the one shown, and the menu that picks it. The address holds the choice (rule 11), but for the first. */
export function useListMenu<V extends string>(label: string, lists: [{ label: string; value: V }, ...{ label: string; value: V }[]]): [V, ReactNode] {
  const { path, query } = useLocation();
  const shown = (lists.find(({ value }) => value === query.get("list")) ?? lists[0]).value;
  const show = (value: V) => {
    const next = new URLSearchParams(query);
    if (value === lists[0].value) next.delete("list");
    else next.set("list", value);
    redirect(`${path}?${next}`);
  };
  return [shown, <Choice key="menu" label={label} value={shown} options={lists} onChange={show} />];
}

/** Every list's toolbar (rule 33): the name and the sort, then Filters, which opens a second row of the other filters. The page's address holds whether it is open (rule 11). */
export function FilterBar({ children, filters, open = false, onOpen }: { children: ReactNode; filters?: ReactNode; open?: boolean; onOpen?: (open: boolean) => void }) {
  const id = useId();
  return (
    <div className="toolbar filter-bar">
      <div className="toolbar-row">
        {children}
        {filters && (
            <button type="button" className="filters-open" aria-expanded={open} aria-controls={id} onClick={() => onOpen?.(!open)}>
            <FilterGlyph />
            Filters
          </button>
        )}
      </div>
      {open && filters && (
        <div id={id} className="toolbar-row filter-fields">
          {filters}
        </div>
      )}
    </div>
  );
}

function FilterGlyph() {
  return (
    <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M2 3h12l-4.5 5.5V13L6.5 11.5V8.5L2 3z" />
    </svg>
  );
}
