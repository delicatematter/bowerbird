// Type-only imports, so `node --test` runs its test without a bundler.
import type { MediaPathChoice, MediaPathOffer } from "./types";

export type MediaPathPick = {
  offers: MediaPathOffer[];
  /** The first writable offer; absent when none is. */
  preselected?: string;
  /** Its files are already there, so want_add places the rest there whatever is picked. */
  fixed: boolean;
};

/** title_lookup's offers; want_add refuses a read-only Media path (#773), so the first writable one is preselected. */
export function mediaPathPick(offers: MediaPathOffer[], choice: MediaPathChoice): MediaPathPick {
  return {
    offers,
    preselected: offers.find((offer) => !offer.read_only)?.media_path_id,
    fixed: choice.reason === "already_there",
  };
}
