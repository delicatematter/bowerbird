// Type-only imports, so `node --test` runs its test without a bundler.
import type { MediaPathChoice, MediaPathOffer } from "./types";

type MediaPathPick = {
  offers: MediaPathOffer[];
  /** The first writable offer; absent when none is. */
  preselected?: string;
  /** Its files are already there, so title_create places the rest there whatever is picked. */
  fixed: boolean;
};

/** metadata_lookup's offers; title_create refuses a read-only Media path, so the first writable one is preselected. */
export function mediaPathPick(offers: MediaPathOffer[], choice: MediaPathChoice): MediaPathPick {
  return {
    offers,
    preselected: offers.find((offer) => !offer.read_only)?.media_path_id,
    fixed: choice.reason === "already_there",
  };
}
