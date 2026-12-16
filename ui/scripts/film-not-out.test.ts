// node --test scripts/
// #1907: a film not out yet reads a film's help, shows its out date once, and says where that
// date comes from; a show not out yet keeps the show's help.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import { done, load, mount, words, type Page } from "./page.ts";

after(done);

const { TitlePage } = await load<{ TitlePage: ComponentType<{ titleId: string; onTab: () => void }> }>("pages/TitlePage.tsx");
const { Wants } = await load<{ Wants: ComponentType }>("pages/Wants.tsx");
const { WANT_STATE_HELP } = await load<{ WANT_STATE_HELP: Record<string, string> }>("words.ts");

const TITLE_ID = "title_larchmont00000000";
const WANT_ID = "want_larchmont00000000";

const counts = { parts_available: 0, parts_missing: 0, parts_needs_help: 0, parts_out: 0, parts_out_all: 0, parts_processing: 0, parts_unreleased: 1 };
const progress = { available: 0, choosing: 0, downloading: 0, missing: 0, needs_help: 0, parts: 1, processing: 0, unreleased: 1 };

function answers(kind: "film" | "show", dates: object, state = "unreleased") {
  const title = {
    id: TITLE_ID, ids: { imdb_id: null, tmdb_id: 7, tvdb_id: null }, kind, name: "Larchmont", needs_pick: false, never_upgrade: false,
    profile_id: "1080p", removed: false, tags: [], year: 2026, status: "continuing",
  };
  const part = {
    absolute: null, choosing: false, id: "part_one", name: null, number: kind === "show" ? 1 : null, out: false, out_date: "2027-03-15",
    queued: false, release_dates: { cinema: null, digital: null, physical: null, air: null, ...dates }, season: kind === "show" ? 1 : null,
    shadowed: false, state: "unreleased", title_id: TITLE_ID,
  };
  const want = {
    added_at: "2026-12-14T09:00:00Z", best_seen: [], choosing: [], id: WANT_ID, last_attempt: null, match_at: null, matched: true, missed: [],
    not_searched: null, out_date: "2027-03-15", picked: [], progress, refusals: 0, released: "2027-03-15",
    scope: { selection: "all", specials: false, future: true }, search_at: null, state, title,
  };
  const seasons = [{ ...counts, bytes: 0, first_out_date: "2027-03-15", last_out_date: "2027-03-15", parts: [part], parts_total: 1, parts_total_out: 0, season: part.season }];
  const summary = {
    ...counts, bytes: 0, downloads: [], held: false, not_found: 0, resolution: null, title, unchecked: null, upgrading: false,
    want_state: state,
  };
  return {
    title_get: { ...summary, file_gone: [], jobs: [], media_files: [], seasons, upgrades: [], want },
    want_get: { seasons, want },
    want_list: { items: [{ ...want, summary }], total: 1, next_offset: null, by_state: [{ state, wants: 1 }] },
    job_list: { items: [], total: 0, next_offset: null },
    tracker_list: { scripts: [], trackers: [] },
    profile_list: { new_want_profile_id: "1080p", new_want_users: {}, profiles: [], titles: {} },
    placement_explain: { choice: null },
  };
}

const titlePage = (kind: "film" | "show", dates: object = {}, state?: string) =>
  mount(() => createElement(TitlePage, { titleId: TITLE_ID, onTab: () => {} }), `/titles/${TITLE_ID}`, answers(kind, dates, state));

/** The tip behind a help mark, found by the thing it is about. */
function help(page: Page, about: string): string {
  const mark = page.find(`About ${about}`, "button");
  return document.getElementById(mark.getAttribute("aria-describedby") ?? "")?.textContent ?? "";
}
const fact = (page: Page, name: string) => words(page.find(name, "dt").nextElementSibling!);
const times = (text: string, date: string) => text.split(date).length - 1;

// Mutation: `wantStateHelp` returning WANT_STATE_HELP for a film: it reads the show's help.
test("a film not out yet reads a film's help; a show keeps the show's", async () => {
  const film = await titlePage("film", { cinema: "2026-12-15" });
  const filmHelp = help(film, "Not out yet");
  assert.match(filmHelp, /digital or disc/);
  const show = await titlePage("show");
  assert.equal(help(show, "Not out yet"), WANT_STATE_HELP.unreleased);
});

// Mutation: the Title page's ReleaseDate shown under a Want not out yet: State reads 15 Mar 2027 twice.
test("a film not out yet shows its out date once, and Released says where it comes from", async () => {
  const film = await titlePage("film", { cinema: "2026-12-15" });
  assert.equal(times(film.text(), "15 Mar 2027"), 1, film.text());
  assert.equal(fact(film, "Released"), "Cinema 15 Dec 2026 ?", "the mark, no second date");
  assert.match(help(film, "Released"), /from cinema/);
});

// Mutation: OutFromCinema ignoring the digital date: a film with one reads the cinema help too.
test("a film with a digital date names it in Released, with no cinema help", async () => {
  const film = await titlePage("film", { cinema: "2026-12-15", digital: "2027-03-15" });
  assert.equal(fact(film, "Released"), "Cinema 15 Dec 2026 · Digital 15 Mar 2027");
  assert.throws(() => film.find("About Released"));
});

// Mutation: the card's fact shown whenever `released` is set: the card reads 15 Mar 2027 twice.
test("a Wants card of a film not out yet shows its out date once", async () => {
  const page = await mount(Wants, "/wants", answers("film", { cinema: "2026-12-15" }));
  const card = page.findAll((element) => element.classList.contains("card-facts"))[0]?.closest("li");
  assert.ok(card);
  assert.equal(times(words(card), "15 Mar 2027"), 1, words(card));
  assert.doesNotMatch(words(card), /Release date/);
});

// Mutation: hiding the date whenever a Want is not out yet: a canceled Want's empty line leaves it nowhere.
test("a canceled film not out yet shows its out date once, on its page and its card", async () => {
  const film = await titlePage("film", { cinema: "2026-12-15" }, "canceled");
  assert.equal(times(film.text(), "15 Mar 2027"), 1, film.text());
  const page = await mount(Wants, "/wants", answers("film", { cinema: "2026-12-15" }, "canceled"));
  const card = page.findAll((element) => element.classList.contains("card-facts"))[0]?.closest("li");
  assert.ok(card);
  assert.equal(times(words(card), "15 Mar 2027"), 1, words(card));
});
