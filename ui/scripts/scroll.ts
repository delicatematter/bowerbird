// The browser's IntersectionObserver stood in for, so a page test can scroll a list to its end.
import { act } from "react";
import { settle } from "./page.ts";

const observers = new Set<FakeObserver>();
let inView = false;

class FakeObserver {
  readonly callback: (entries: { isIntersecting: boolean }[]) => void;
  constructor(callback: (entries: { isIntersecting: boolean }[]) => void) {
    this.callback = callback;
  }
  observe() {
    observers.add(this);
    // As the browser does: a new observer reports at once.
    if (inView) queueMicrotask(() => observers.has(this) && this.callback([{ isIntersecting: true }]));
  }
  disconnect() {
    observers.delete(this);
  }
  report() {
    this.callback([{ isIntersecting: inView }]);
  }
}
Object.assign(globalThis, { IntersectionObserver: FakeObserver });

/** The end of every list is out of view until `scrollToEnd`; call before each mount. */
export function scrollToTop() {
  inView = false;
}

/** Scrolls the end of the list into view, and lets every page it asks for arrive. */
export async function scrollToEnd() {
  inView = true;
  await act(async () => [...observers].forEach((observer) => observer.report()));
  for (let round = 0; round < 10; round++) await settle();
}
