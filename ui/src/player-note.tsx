// Why nothing is known of the plays, where a condition needs them.
import { usePlayer } from "./common";
import { Link } from "./router";

/** `unlisted`: the players connected do not have it. Nothing while one syncs, or while that is not known. */
export function PlayerNote({ unlisted, className = "" }: { unlisted?: boolean; className?: string }) {
  const player = usePlayer();
  const words = `type-small ${className}`.trim();
  if (player === undefined) return null;
  if (player === "syncs") return unlisted ? <span className={words}>No player lists it</span> : null;
  return (
    <span className={words}>
      <Link to="/settings/connections">{player === "none" ? "No player connected" : "Sync watch data: off"}</Link>
    </span>
  );
}
