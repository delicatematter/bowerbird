// A choosing Job's Releases, best first: on the Want page and in an open Job's story.
import { Th } from "./columns";
import { useChoices, ReleaseName, When } from "./common";
import { TrackerNames } from "./tracker-names";
import type { Choosing, LevelSummary, ProfileSummary, Rate } from "./types";
import { levelWords, perHourWithin, qualityLead, rateBytes, sizeLabel } from "./words";

export function ChoosingTable({ choosing, profileId }: { choosing: Choosing; profileId: string | null }) {
  const choices = useChoices();
  const profile: ProfileSummary | undefined =
    choices.status === "ready" ? choices.value.profiles.find((p) => p.id === profileId) : undefined;
  const level = (n: number) => {
    const found = profile?.levels[n - 1];
    return found ? levelWords(found) : `Level ${n}`;
  };
  return (
    <table className="list releases stack">
      <thead>
        <tr>
          <th>Release</th>
          <th>Quality</th>
          <th>Size</th>
          <Th tip="column.per_hour">Per hour</Th>
          <Th tip="column.level">Level</Th>
          <th>Published</th>
          <th>Tracker</th>
        </tr>
      </thead>
      <tbody>
        {choosing.collected.map((seen, at) => (
          <tr key={seen.name}>
            <td className="release-name" data-label="Release">
              <ReleaseName name={seen.name} />
              {at === 0 && <span className="pill best">Best</span>}
            </td>
            <td data-label="Quality">{seen.quality ? qualityLead(seen.quality) : ""}</td>
            <td data-label="Size">{seen.quality?.size != null ? sizeLabel(seen.quality.size) : ""}</td>
            <td data-label="Per hour">
              {rateWithin(seen.rate, profile?.levels[seen.level - 1])}
            </td>
            <td data-label="Level">
              {level(seen.level)}
              {seen.on_target && ", on target"}
            </td>
            <td data-label="Published"><When at={seen.published_at} /></td>
            <td data-label="Tracker">
              <TrackerNames ids={seen.indexers} />
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** A collected Release's Rate, written on the side of its Level's range it is on. */
function rateWithin(rate: Rate | null, level?: LevelSummary): string {
  const bytes = rate ? rateBytes(rate) : null;
  return bytes == null ? "" : perHourWithin(bytes, level);
}
