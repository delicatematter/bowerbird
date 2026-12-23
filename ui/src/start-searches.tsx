// A change of many Titles asks here whether its searches and replacements start (BEHAVIORS 2.20, 8.40).
import { Checkbox } from "./checkbox";
import { PREVIEW_WORDS } from "./words";

export function StartSearches({ on, count, disabled, onChange }: { on: boolean; count?: string; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <div className="start-searches">
      <Checkbox type="switch" on={on} label={PREVIEW_WORDS.start} disabled={disabled} onChange={onChange} />
      <span>{PREVIEW_WORDS.start}</span>
      {count && <span className="tone-info">{count}</span>}
    </div>
  );
}
