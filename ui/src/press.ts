// What leaving a field changes on the page waits for the end of the press that left it: a button that moved between
// press and release would get no click. It is made before that press's click, so a Save counts what was typed.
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

/** A gate that the presses on `target` open and close. */
export function pressesOn(target: EventTarget) {
  const gate = pressGate();
  target.addEventListener("mousedown", gate.down, true);
  // At once: a timer would run after the click, and React draws what this changes before it.
  target.addEventListener("mouseup", gate.up, true);
  // A drag, or a menu the system draws, takes the release for itself.
  target.addEventListener("mousemove", (event) => (event as MouseEvent).buttons === 0 && gate.up(), true);
  return gate.after;
}

export const afterPress = typeof window === "undefined" ? pressGate().after : pressesOn(window);
