// A collecting Job's Releases, best first: on the Want page and in an open Job's story.
import { useChoices } from "./common";
import type { Collecting, ProfileSummary } from "./types";
import { levelWords, perHourWithin, qualityLead, sizeLabel, timeLabel } from "./words";

export function ChoosingTable({ collecting, profileId }: { collecting: Collecting; profileId: string | null }) {
  const choices = useChoices();
  const profile: ProfileSummary | undefined =
    choices.status === "ready" ? choices.value.profiles.find((p) => p.id === profileId) : undefined;
  const level = (n: number) => {
    const found = profile?.levels[n - 1];
    return found ? levelWords(found) : `level ${n}`;
  };
  return (
    <table className="list releases stack">
      <thead>
        <tr>
          <th>Release</th>
          <th>Quality</th>
          <th>Size</th>
          <th>GB/h</th>
          <th>Level</th>
          <th>Published</th>
          <th>Indexer</th>
        </tr>
      </thead>
      <tbody>
        {collecting.collected.map((seen, at) => (
          <tr key={seen.name}>
            <td className="release-name" data-label="Release">
              <code className="release">{seen.name}</code>
              {at === 0 && <span className="pill pill-done best">Best</span>}
            </td>
            <td data-label="Quality">{seen.quality ? qualityLead(seen.quality) : ""}</td>
            <td data-label="Size">{seen.quality?.size != null ? sizeLabel(seen.quality.size) : ""}</td>
            <td data-label="GB/h">
              {seen.bytes_per_hour != null ? perHourWithin(seen.bytes_per_hour, profile?.levels[seen.level - 1]) : ""}
            </td>
            <td data-label="Level">
              {level(seen.level)}
              {seen.on_target && ", on target"}
            </td>
            <td data-label="Published">{timeLabel(seen.published_at)}</td>
            <td data-label="Indexer">{seen.indexers.join(", ")}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
