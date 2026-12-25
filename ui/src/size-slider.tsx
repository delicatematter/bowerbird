// A file's size against its Profile's target and allowed range (docs/components.md, Size slider).
import { type CSSProperties, Fragment, type ReactNode } from "react";
import { useChoices } from "./common";
import { across } from "./range-track";
import { averageOf, heldSizes, levelOf, placedOn, scaleTo, sizesAt, type Sizes } from "./size-scale";
import type { ProfileSummary, TitleReadOutput } from "./types";
import { levelBrief } from "./profile-levels";
import { isShow, seeksBetter, sizeHeading, sizeLabel, sizeSpan, spanMinutes } from "./words";

/** `scale` is where the track ends, in bytes (`scaleTo`); `label` stands over the dot. */
export function SizeSlider(props: { sizes: Sizes; scale: number; held?: number; label?: string }) {
  const { sizes, scale, held, label } = props;
  const { range, target, at } = placedOn(scale, sizes, held);
  const said = [held !== undefined && sizeLabel(held), sizes.target !== null && `Target ${sizeLabel(sizes.target)}`].filter(Boolean).join(", ");
  return (
    <span className="size-slider" role="img" aria-label={said}>
      {label && at !== null && (
        <span className="size-slider-label type-control" style={{ "--at": `${at}%` } as CSSProperties}>
          {label}
        </span>
      )}
      <span className="size-slider-track">
        <span className="size-slider-line" data-mark="track" />
        <span className="size-slider-range" data-mark="range" style={across(range)} />
        {target && <span className="size-slider-target" data-mark="target" style={across(target)} />}
        {at !== null && <span className="size-slider-dot" data-mark="dot" style={{ left: `${at}%` }} />}
      </span>
    </span>
  );
}

/** The slider with its headline and what its two marks mean. */
export function SizePanel(props: { heading: ReactNode; sizes: Sizes; scale: number; held?: number; label?: string; /** Only its room. */ hidden?: boolean }) {
  const { heading, sizes, hidden, ...slider } = props;
  return (
    <section className={`panel size-panel${hidden ? " held-room" : ""}`} aria-hidden={hidden || undefined}>
      <h2 className="type-title">{heading}</h2>
      <SizeSlider sizes={sizes} {...slider} />
      <p className="size-legend type-small">
        {sizes.target !== null && <Mark kind="target" name="Target" />}
        <Mark kind="range" name="Allowed" value={sizeSpan(sizes.min, sizes.max)} />
      </p>
    </section>
  );
}

function Mark({ kind, name, value }: { kind: "target" | "range"; name: string; value?: ReactNode }) {
  return (
    <span>
      <span className={`size-legend-mark size-slider-${kind}`} data-mark={kind} aria-hidden="true" />
      <span className="tone-info">{name}</span> <span className="figure">{value}</span>
    </span>
  );
}

/** What a Profile takes for a Title: its file, or a show's average episode. Undefined with no running time to size by. */
export function sizesFor(got: TitleReadOutput, profile: ProfileSummary) {
  const show = isShow(got.title.kind);
  const files = heldSizes(got.media_files);
  const held = show ? averageOf(files) : files[0];
  const minutes = got.seasons.flatMap((group) => group.parts ?? []).map((part) => spanMinutes(part.running)).find((one) => one);
  const seconds = held?.seconds ?? (minutes ?? 0) * 60;
  // Another Profile's Levels are not the ones the file was judged by, and a better file is wanted at the first.
  const better = got.media_files.some((file) => seeksBetter(got.title, file));
  const level = levelOf(profile.levels, profile.id === got.title.profile_id && !better ? held : undefined);
  if (!level || seconds === 0) return undefined;
  const at = sizesAt(level, seconds);
  // An average is near, not exact.
  return { held, level, sizes: show && at.target !== null ? { ...at, target: Number(at.target.toPrecision(2)) } : at };
}

/** The size each Profile aims for on this Title, for its Preview. */
export function useAim(got: TitleReadOutput): (profileId: string) => string | undefined {
  const choices = useChoices();
  return (profileId) => {
    const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
    const target = profile && sizesFor(got, profile)?.sizes.target;
    return target ? sizeLabel(target) : undefined;
  };
}

/** What each Profile aims for here, beside its name: "2160p, 7.8 GB an episode". */
export function useSizeBrief(got: TitleReadOutput): (profileId: string) => string | undefined {
  const choices = useChoices();
  return (profileId) => {
    const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
    const judged = profile && sizesFor(got, profile);
    const target = judged?.sizes.target;
    return levelBrief(judged?.level ?? profile?.levels[0], target ? `${sizeLabel(target)}${isShow(got.title.kind) ? " an episode" : ""}` : undefined);
  };
}

/**
 * A Title's panel under the Profile it has or, once another is picked, that one: its file, or a show's average episode,
 * against that Profile's sizes. None where there is no running time to size it
 * by; with no Profile its room is held, so picking one moves nothing (rule 34).
 */
export function TitleSizes({ got, profileId }: { got: TitleReadOutput; profileId: string | null }) {
  const choices = useChoices();
  const profiles = choices.status === "ready" ? choices.value.profiles : [];
  const profile = profileId === null ? profiles[0] : profiles.find((one) => one.id === profileId);
  const judged = profile && sizesFor(got, profile);
  if (!judged) return null;
  const { sizes, held } = judged;
  const show = isShow(got.title.kind);
  const size = held?.bytes;
  const heading = sizeHeading({ show, held: size, target: sizes.target });
  // Another Profile's target is not in force yet.
  const aim = profileId !== got.title.profile_id && sizes.target !== null ? sizeLabel(sizes.target) : undefined;
  return (
    <SizePanel
      hidden={profileId === null}
      heading={
        aim
          ? heading.split(aim).map((words, at) => (
              <Fragment key={at}>
                {at > 0 && <span className="tone-pending">{aim}</span>}
                {words}
              </Fragment>
            ))
          : heading
      }
      sizes={sizes}
      scale={scaleTo([sizes], held && [held.bytes])}
      held={held?.bytes}
      label={size === undefined ? undefined : show ? "Average episode" : "This file"}
    />
  );
}
