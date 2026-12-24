/** Asked before the page is left: false stays, and `go` leaves later, as asked. */
export type LeaveGuard = (go: () => void) => boolean;

/** The guards of the page's unsaved forms. They come and go in any order; the newest one asks. */
export function leaveGuards() {
  const held: LeaveGuard[] = [];
  return {
    /** Returns what takes `guard` away again. */
    add: (guard: LeaveGuard) => {
      held.push(guard);
      return () => {
        const at = held.indexOf(guard);
        if (at >= 0) held.splice(at, 1);
      };
    },
    any: () => held.length > 0,
    /** Whether the page may be left now. */
    ask: (go: () => void) => held.at(-1)?.(go) ?? true,
  };
}
