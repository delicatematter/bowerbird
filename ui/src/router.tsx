// A few routes do not need a router library: the path, history.pushState and popstate.
import { createContext, useContext, useEffect, useState, type MouseEvent, type ReactNode } from "react";
import { leaveGuards } from "./leave-guards";
import { loadsNewUi } from "./newer-ui";
import { isStepChange } from "./onboarding";

const CHANGE = "bowerbird:navigate";

// Ours: the browser restores before a page has drawn what it had.
history.scrollRestoration = "manual";

/** Asked before leaving by a link or Back. */
const leaving = leaveGuards();
/** The open dialog's close: Back closes it instead of leaving the page. */
let closing: (() => void) | null = null;
/** The next popstate is a `go` the guard let through. */
let passing = false;
let shown = location.pathname + location.search;
/** Set by a page that carries unsaved values from one address to the next, where `leaving` would ask. */
let carrying = false;
const running = document.querySelector('script[src^="/assets/"]')?.getAttribute("src") ?? undefined;

/** Loads the address just moved to from the server, when that has a newer UI. */
function reloaded(): boolean {
  // `leaving` is still set when a person chose to leave without saving: a reload would make the browser ask again.
  if (!loadsNewUi(running, leaving.any() || carrying)) return false;
  location.reload();
  return true;
}

// Registered before any page's listener, so a declined Back reaches none of them. The
// browser has already moved; pushing the shown address back undoes it.
window.addEventListener("popstate", (event) => {
  if (passing) {
    passing = false;
  } else if (closing || !leaving.ask(() => ((passing = true), history.back()))) {
    event.stopImmediatePropagation();
    history.pushState(null, "", shown);
    closing?.();
    return;
  }
  shown = location.pathname + location.search;
  if (reloaded()) event.stopImmediatePropagation();
});

export const addLeaveGuard = leaving.add;

/** Returns the close it replaced, to put back when this dialog goes. */
export function setBackCloses(close: (() => void) | null): (() => void) | null {
  const before = closing;
  closing = close;
  return before;
}

/** While `carried`, moving between pages keeps the running UI, and with it what the page holds. */
export function useCarried(carried: boolean) {
  useEffect(() => {
    carrying = carried;
    return () => {
      carrying = false;
    };
  }, [carried]);
}

export function navigate(to: string) {
  if (!leaving.ask(() => go(to))) return;
  go(to);
}

/** Where a page was left: how far down, and the link followed with its distance from the window's top. */
type Place = { scroll: number; to: string; top?: number };

const linkTo = (to: string) => document.querySelector(`main a[href="${CSS.escape(to)}"]`);

/** By the link first: the Library's off-screen cards have only a guessed height, so the same distance down can be another card. */
function returnTo(place: Place | null) {
  window.scrollTo(0, place?.scroll ?? 0);
  const align = () => {
    const top = place?.top === undefined ? undefined : linkTo(place.to)?.getBoundingClientRect().top;
    if (top !== undefined && place?.top !== undefined) window.scrollBy(0, top - place.top);
  };
  align();
  // Again once the cards now in the window have their own height.
  requestAnimationFrame(align);
}

function go(to: string) {
  if (isStepChange(location.pathname, to)) history.replaceState(null, "", to);
  else {
    // Back to this entry returns to where the person was.
    history.replaceState({ scroll: window.scrollY, to, top: linkTo(to)?.getBoundingClientRect().top } satisfies Place, "");
    history.pushState(null, "", to);
  }
  shown = location.pathname + location.search;
  if (reloaded()) return;
  window.dispatchEvent(new Event(CHANGE));
  window.scrollTo(0, 0);
}

/** Swaps this history entry's address for `to`, so Back skips the one left. */
export function redirect(to: string) {
  history.replaceState(history.state, "", to);
  shown = location.pathname + location.search;
  window.dispatchEvent(new Event(CHANGE));
}

/** The path and query string, e.g. `/wants?state=stuck`; a new query alone re-renders too. `popped`: Back or Forward led here. */
export function useLocation(): { path: string; query: URLSearchParams; popped: boolean } {
  const [{ href, popped }, setAt] = useState({ href: location.pathname + location.search, popped: false });
  useEffect(() => {
    const at = (popped: boolean) => setAt((was) => {
      const href = location.pathname + location.search;
      return was.href === href && was.popped === popped ? was : { href, popped };
    });
    const update = () => at(false);
    const back = (event: PopStateEvent) => {
      at(true);
      // After React draws the page from what it remembers.
      requestAnimationFrame(() => returnTo(event.state as Place | null));
    };
    window.addEventListener("popstate", back);
    window.addEventListener(CHANGE, update);
    return () => {
      window.removeEventListener("popstate", back);
      window.removeEventListener(CHANGE, update);
    };
  }, []);
  const url = new URL(href, location.origin);
  return { path: url.pathname, query: url.searchParams, popped };
}

/** Set by `Modal`: a dialog's state lives in the page that opened it, which a same-tab link would drop. */
export const InDialog = createContext(false);

/** Whether the page at an address is closed to a person, as every page but setup is until setup ends. A link to it is only its words. */
export const Closed = createContext<(to: string) => boolean>(() => false);

/**
 * `pointerOnly`: a second link beside one that names the place, skipped by the keyboard and screen readers. Inside a
 * dialog it opens a new tab. `current`: a navigation list's link to the page shown.
 */
export function Link(props: { to: string; className?: string; title?: string; pointerOnly?: boolean; current?: boolean; children: ReactNode }) {
  const inDialog = useContext(InDialog);
  const closed = useContext(Closed)(props.to);
  if (closed) return <span className={props.className} title={props.title}>{props.children}</span>;
  const onClick = (event: MouseEvent) => {
    if (inDialog) return;
    // Let the browser handle new-tab and other modified clicks.
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    event.preventDefault();
    navigate(props.to);
  };
  return (
    <a
      href={props.to}
      className={props.className}
      title={props.title}
      target={inDialog ? "_blank" : undefined}
      rel={inDialog ? "noreferrer" : undefined}
      onClick={onClick}
      tabIndex={props.pointerOnly ? -1 : undefined}
      aria-hidden={props.pointerOnly || undefined}
      aria-current={props.current ? "page" : undefined}
    >
      {props.children}
    </a>
  );
}
