// What the strip under the top menu shows of the running Tasks.
// node --test runs this file, and node needs the extension on a runtime import.
import { scanFar, type Far } from "./setup-arr.ts";
import type { ScanProgress, Task } from "./types.ts";

/** The first of them alone. Only a scan that listed its folders says how far it is. */
export function stripOf(running: Task[], scans: ReadonlyMap<string, ScanProgress>): { task: Task; far?: Far } | undefined {
  const task = running[0];
  if (!task) return undefined;
  const at = task.change.kind === "media_path.scan" ? scans.get(task.name) : undefined;
  return { task, far: at?.done != null && at.files > 0 ? scanFar(at.files, at.done) : undefined };
}
