/** The share of the gap a drawing closes in a second at first, and the least it moves in one, so it also arrives. */
const CLOSING = 5;
const LEAST = 0.25;

/** The share drawn `dt` seconds after `shown`, on its way to `goal`: never past it, and back at once when less is done. */
export function eased(shown: number, goal: number, dt: number): number {
  if (goal <= shown) return goal;
  return Math.min(goal, shown + Math.max((goal - shown) * (1 - Math.exp(-dt * CLOSING)), LEAST * dt));
}
