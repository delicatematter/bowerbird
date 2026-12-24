// What leaving a field changes on the page waits for the end of the press that left it: a button that moved between
// press and release would get no click.
// node --test runs this file.

export function pressGate() {
  let pressed = false;
  let waiting: (() => void)[] = [];
  const up = () => {
    pressed = false;
    const due = waiting;
    waiting = [];
    for (const run of due) run();
  };
  return {
    down: () => {
      pressed = true;
    },
    up,
    /** Runs `change` now, or once the press underway has ended. */
    after: (change: () => void) => {
      if (pressed) waiting.push(change);
      else change();
    },
  };
}

const gate = pressGate();
export const afterPress = gate.after;

if (typeof window !== "undefined") {
  window.addEventListener("mousedown", gate.down, true);
  // The click comes right after the release, in the same task.
  window.addEventListener("mouseup", () => setTimeout(gate.up), true);
  // A drag, or a menu the system draws, takes the release for itself.
  window.addEventListener("mousemove", (event) => event.buttons === 0 && gate.up(), true);
}
