// A few routes do not need a router library: the path, history.pushState and popstate.
import { useEffect, useState, type MouseEvent, type ReactNode } from "react";

const CHANGE = "bowerbird:navigate";

// Ours: the browser restores before a page has drawn what it had.
history.scrollRestoration = "manual";

/** Asked before leaving by a link: false stays. One at a time, set by a page with unsaved changes. */
let leaving: (() => boolean) | null = null;

export function setLeaveGuard(guard: (() => boolean) | null) {
  leaving = guard;
}

export function navigate(to: string) {
  if (leaving && !leaving()) return;
  // Back to this entry returns to where the person was.
  history.replaceState({ scroll: window.scrollY }, "");
  history.pushState(null, "", to);
  window.dispatchEvent(new Event(CHANGE));
  window.scrollTo(0, 0);
}

/** Swaps this history entry's address for `to`: an old address, so Back skips it. */
export function redirect(to: string) {
  history.replaceState(history.state, "", to);
  window.dispatchEvent(new Event(CHANGE));
}

/** The path and query string, e.g. `/wants?state=stuck`; a new query alone re-renders too. */
export function useLocation(): { path: string; query: URLSearchParams } {
  const [href, setHref] = useState(location.pathname + location.search);
  useEffect(() => {
    const update = () => setHref(location.pathname + location.search);
    const back = (event: PopStateEvent) => {
      update();
      const scroll = (event.state as { scroll?: number } | null)?.scroll ?? 0;
      // After React draws the page from what it remembers.
      requestAnimationFrame(() => window.scrollTo(0, scroll));
    };
    window.addEventListener("popstate", back);
    window.addEventListener(CHANGE, update);
    return () => {
      window.removeEventListener("popstate", back);
      window.removeEventListener(CHANGE, update);
    };
  }, []);
  const url = new URL(href, location.origin);
  return { path: url.pathname, query: url.searchParams };
}

export function Link(props: { to: string; className?: string; children: ReactNode }) {
  const onClick = (event: MouseEvent) => {
    // Let the browser handle new-tab and other modified clicks.
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    event.preventDefault();
    navigate(props.to);
  };
  return (
    <a href={props.to} className={props.className} onClick={onClick}>
      {props.children}
    </a>
  );
}
