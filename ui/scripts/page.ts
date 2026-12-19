// A page drawn by React in node on happy-dom, for tests that click: the operations answered
// from a table, and every call kept (docs/architecture/ui.md).
import { GlobalRegistrator } from "@happy-dom/global-registrator";
import assert from "node:assert/strict";
import { mock } from "node:test";
import { act, createElement, type ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { createServer, type ViteDevServer } from "vite";
import { currentTest } from "./watchdog.ts";

GlobalRegistrator.register({ url: "http://127.0.0.1/" });
const happyDOM = (globalThis as unknown as { happyDOM: { setURL: (url: string) => void } }).happyDOM;

// A failed assert on a node formats happy-dom's whole window (#2101), so the strict asserts compare
// each node as a short unique name. Only plain objects and arrays are walked: a node inside a Map,
// a Set or a class instance still reaches node:assert as it is.
const nodeIds = new WeakMap<Node, number>();
let nodes = 0;
const asName = (value: unknown, depth = 0): unknown => {
  if (value instanceof Node) {
    if (!nodeIds.has(value)) nodeIds.set(value, ++nodes);
    const shown = value instanceof Element ? value.outerHTML.slice(0, 120) : value.nodeName;
    return `node ${nodeIds.get(value)}: ${shown}`;
  }
  if (depth > 20 || typeof value !== "object" || value === null) return value;
  if (Array.isArray(value)) return value.map((item) => asName(item, depth + 1));
  if (Object.getPrototypeOf(value) !== Object.prototype) return value;
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, asName(item, depth + 1)]));
};
for (const name of ["equal", "notEqual", "deepEqual", "notDeepEqual", "strictEqual", "notStrictEqual", "deepStrictEqual", "notDeepStrictEqual"] as const) {
  const compare = assert[name] as (actual: unknown, expected: unknown, ...rest: unknown[]) => void;
  assert[name] = ((actual: unknown, expected: unknown, ...rest: unknown[]) => compare(asName(actual), asName(expected), ...rest)) as never;
}

/** A page that calls this often in one mount calls in a loop. */
const MOST_CALLS = 2000;
let looping = false;

/** Rounds `until` waits before it fails its test. */
const MOST_ROUNDS = 1000;

/** One operation call the page made. */
export type Call = { name: string; args: Record<string, unknown> };

/** By operation name, or by path for the rest (`/auth/session`): a value, or a function of the arguments, which may return a promise to answer later; a `refusal` refuses. */
export type Answers = Record<string, unknown | ((args: Record<string, unknown>) => unknown)>;

let answers: Answers = {};
export const calls: Call[] = [];

const respond = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });

Object.assign(globalThis, {
  IS_REACT_ACT_ENVIRONMENT: true,
  // The stream never answers: a test sends its Events and Nudges through `emit`.
  fetch: async (input: string, init?: { body?: string }) => {
    const path = String(input);
    const operation = /\/api\/v1\/operations\/([^/?]+)/.exec(path)?.[1];
    if (!operation) {
      if (!(path in answers)) return new Promise(() => {});
      // A function answers each fetch afresh: a Response's body reads once.
      const answer = answers[path];
      const body = typeof answer === "function" ? (answer as (args: Record<string, unknown>) => unknown)({}) : answer;
      return body instanceof Response ? body : respond(body);
    }
    const name = decodeURIComponent(operation);
    const args = init?.body ? (JSON.parse(init.body) as Record<string, unknown>) : {};
    // Never answered, so the loop stops; `settle` fails the test.
    if (calls.length >= MOST_CALLS) return new Promise(() => (looping = true));
    calls.push({ name, args });
    if (!(name in answers)) return respond({ error: { kind: "not_found", message: `no answer for ${name}` } }, 404);
    const answer = answers[name];
    const body = await (typeof answer === "function" ? (answer as (args: Record<string, unknown>) => unknown)(args) : answer);
    return body instanceof Response ? body : respond(body);
  },
});

/** An answer that refuses the call, as the server's operations do. */
export const refusal = (kind: string, message: string, status = 400) => respond({ error: { kind, message } }, status);

let vite: ViteDevServer | undefined;

/** A module of `src/`, from the one module graph every load in this test shares. */
export async function load<T>(path: string): Promise<T> {
  vite ??= await createServer({
    configFile: false,
    root: new URL("..", import.meta.url).pathname,
    logLevel: "silent",
    server: { middlewareMode: true, hmr: false, ws: false },
    appType: "custom",
    optimizeDeps: { noDiscovery: true, include: [] },
  });
  return (await vite.ssrLoadModule(`/src/${path}`)) as T;
}

/** Lets the page's calls answer and React draw what they bring. */
export async function settle() {
  await act(async () => {
    for (let round = 0; round < 5; round++) await new Promise((done) => setTimeout(done, 0));
  });
  if (looping) throw new Error(`"${currentTest}": the page made ${MOST_CALLS} calls in one mount, so it calls in a loop`);
  const unheaded = unheadedLabels();
  if (unheaded.length > 0) throw new Error(`"${currentTest}": a .stack table's header differs from its cells' labels (ui.md): ${unheaded.join("; ")}`);
}

/** #2371: each `.stack` cell whose `data-label` differs from its column's header, as `label ≠ header`. */
function unheadedLabels(): string[] {
  return [...document.querySelectorAll("table.stack")].flatMap((table) => {
    const head = [...table.querySelectorAll(":scope > thead > tr:first-child > th")].flatMap((th) =>
      Array<string>((th as HTMLTableCellElement).colSpan || 1).fill(words(th)),
    );
    return [...table.querySelectorAll(":scope > tbody > tr")].flatMap((row) => {
      let column = 0;
      return [...row.querySelectorAll(":scope > td")].flatMap((cell) => {
        const at = column;
        column += (cell as HTMLTableCellElement).colSpan || 1;
        const label = cell.getAttribute("data-label");
        return label === null || head[at] === label ? [] : [`${label} ≠ ${head[at] ?? "no header"}`];
      });
    });
  });
}

/** Runs `round` until `ready`, failing the test after `MOST_ROUNDS` rounds. */
export async function until(what: string, ready: () => boolean, round: () => Promise<unknown>) {
  for (let rounds = 0; rounds < MOST_ROUNDS; rounds++) {
    if (ready()) return;
    await round();
  }
  throw new Error(`"${currentTest}": waited ${MOST_ROUNDS} rounds for ${what}`);
}

/** Runs `step` with the clock stopped: only timers already due fire (#2057). */
export async function stopped(step: Promise<void>) {
  let finished = false;
  const run = step.finally(() => (finished = true));
  const tick = async () => {
    mock.timers.tick(0);
    await new Promise((resolve) => setImmediate(resolve));
  };
  await until("the step to finish", () => finished, tick);
  await run;
}

/** `step`, then the clock stepped past the re-read it starts (`rereader`). */
export async function stepped(step: () => Promise<void>) {
  mock.timers.enable({ apis: ["setTimeout"] });
  try {
    await stopped(Promise.resolve(step()));
    mock.timers.tick(1000);
    await stopped(settle());
  } finally {
    mock.timers.reset();
  }
  await settle();
}

/** Every element under `element` that `keep` takes, in document order. */
export const all = (element: Element, keep: (element: HTMLElement) => boolean) =>
  [...element.querySelectorAll<HTMLElement>("*")].filter(keep);

/** Its text, runs of space made one. */
export const words = (element: Node) => (element.textContent ?? "").replace(/\s+/g, " ").trim();

/** The shared bin: a button with the bin icon and no text. */
export const isBin = (element: HTMLElement) => element.tagName === "BUTTON" && element.classList.contains("bin-button") && words(element) === "";

export type Page = {
  text: () => string;
  /** The innermost element whose text or aria-label is `name`, with `tag` if given. */
  find: <E extends HTMLElement = HTMLElement>(name: string | RegExp, tag?: string) => E;
  findAll: (keep: (element: HTMLElement) => boolean) => HTMLElement[];
  click: (element: HTMLElement) => Promise<void>;
  choose: (select: HTMLSelectElement, value: string) => Promise<void>;
  /** Replaces the input's text, as typing does. */
  type: (input: HTMLInputElement, text: string) => Promise<void>;
  /** A key pressed in the element, as `Enter`. */
  press: (element: HTMLElement, key: string) => Promise<void>;
  /** Focus moves out of the element, as a click or Tab elsewhere does. */
  leave: (element: HTMLElement) => Promise<void>;
  /** Path and query. */
  address: () => string;
};

const named = (element: HTMLElement, name: string | RegExp) =>
  [element.getAttribute("aria-label") ?? "", words(element)].some((said) =>
    typeof name === "string" ? said === name : name.test(said),
  );

// The page still drawn: a failed test leaves it, and its ticking clock would keep node running.
let drawn: (() => Promise<void>) | undefined;

/** Draws `component` at `address` in place of the page before; `calls` starts empty. */
export async function mount(component: ComponentType, address: string, given: Answers): Promise<Page> {
  await drawn?.();
  const common = await load<{ forgetLoaded: () => void }>("common.tsx");
  common.forgetLoaded();
  answers = given;
  calls.length = 0;
  looping = false;
  happyDOM.setURL(new URL(address, location.href).href);
  const root = document.createElement("div");
  document.body.appendChild(root);
  const react = createRoot(root);
  await act(async () => react.render(createElement(component)));
  const unmount = async () => {
    if (drawn !== unmount) return;
    drawn = undefined;
    await act(async () => react.unmount());
    root.remove();
  };
  drawn = unmount;
  await settle();
  const findAll = (keep: (element: HTMLElement) => boolean) => all(root, keep);
  return {
    text: () => words(root),
    findAll,
    find<E extends HTMLElement>(name: string | RegExp, tag?: string) {
      const found = findAll((element) => (!tag || element.tagName === tag.toUpperCase()) && named(element, name));
      if (found.length === 0) throw new Error(`nothing named ${name} on the page: ${root.textContent}`);
      return found[found.length - 1] as E;
    },
    async click(element) {
      await act(async () => element.click());
      await settle();
    },
    async choose(select, value) {
      select.value = value;
      await act(async () => select.dispatchEvent(new Event("change", { bubbles: true })));
      await settle();
    },
    async type(input, text) {
      // React skips a value it set itself: only the prototype's setter makes the change reach it.
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, text);
      // On happy-dom React takes its old-browser path: it reads a typed value on keyup after focusin, not on input.
      await act(async () => {
        input.dispatchEvent(new Event("focusin", { bubbles: true }));
        input.dispatchEvent(new Event("keyup", { bubbles: true }));
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
      await settle();
    },
    async press(element, key) {
      await act(async () => element.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })));
      await settle();
    },
    async leave(element) {
      await act(async () => element.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
      await settle();
    },
    address: () => location.pathname + location.search,
  };
}

/** Stops the module server and the window, so the test process can end. */
export async function done() {
  await drawn?.();
  await vite?.close();
  vite = undefined;
  await GlobalRegistrator.unregister();
}
