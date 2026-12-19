// A Title as `title_list` lists it, and its answer paged as the server pages it, for the Library's tests.

type Row = { title: { id: string } & Record<string, unknown> } & Record<string, unknown>;

/** A held 1080p film; `over` sets any field, `title` any of its Title's. `n` dates it: a lower `n` came later. */
export function listed(id: string, n: number, over: Record<string, unknown> & { title?: Record<string, unknown> } = {}): Row {
  const { title, ...rest } = over;
  return {
    title: { id, kind: "film", name: id, year: 2019, ids: {}, profile_id: null, locked: false, removed: false, needs_pick: false, tags: [], ...title },
    added_at: new Date(Date.UTC(2026, 0, 1) - n * 60_000).toISOString(),
    bytes: 2_000_000_000,
    downloads: [],
    hdr: null,
    held: true,
    media_path_id: null,
    not_found: 0,
    parts_available: 1,
    parts_missing: 0,
    parts_needs_help: 0,
    parts_out: 1,
    parts_out_all: 1,
    parts_processing: 0,
    parts_unreleased: 0,
    per_hour: null,
    resolution: "1080p",
    target: null,
    unchecked: null,
    upgrading: false,
    want_state: null,
    wants_better: false,
    warned: false,
    watched: null,
    ...rest,
  };
}

/** `title_list` over `rows`, a page at a time; `mediaPaths` in order. */
export const titleList = (rows: object[], mediaPaths: string[] = []) => (args: Record<string, unknown>) => {
  const offset = Number(args.offset ?? 0);
  const items = rows.slice(offset, offset + Number(args.limit ?? 100));
  const next = offset + items.length;
  return { items, total: rows.length, next_offset: next < rows.length ? next : null, all: rows.length, media_paths: mediaPaths.map((media_path_id) => ({ media_path_id, titles: 0 })) };
};
