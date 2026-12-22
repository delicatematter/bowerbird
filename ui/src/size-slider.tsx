// A file's size against its Profile's target and allowed range (docs/components.md, Size slider).
import { type CSSProperties, Fragment, type ReactNode } from "react";
import { useChoices } from "./common";
import { averageOf, heldSizes, levelOf, placedOn, scaleTo, sizesAt, type Sizes, rowScale } from "./size-scale";
import type { ProfileSummary, TitleFile, TitleGetOutput } from "./types";
import { isShow, sizeHeading, sizeLabel, sizeSpan, spanMinutes } from "./words";

const across = ({ from, to }: { from: number; to: number }) => ({ left: `${from}%`, width: `${to - from}%` });

/** `scale` is where the track ends, in bytes (`scaleTo`); `label` stands over the dot. `small` is a table row's: the target and the dot alone. */
export function SizeSlider(props: { sizes: Sizes; scale: number; held?: number; label?: string; small?: boolean }) {
  const { sizes, scale, held, label, small } = props;
  const { range, target, at } = placedOn(scale, sizes, held);
  const said = [held !== undefined && sizeLabel(held), sizes.target !== null && `Target ${sizeLabel(sizes.target)}`].filter(Boolean).join(", ");
  return (
    <span className={`size-slider${small ? " small" : ""}`} role="img" aria-label={said}>
      {label && at !== null && (
        <span className="size-slider-label type-control" style={{ "--at": `${at}%` } as CSSProperties}>
          {label}
        </span>
      )}
      <span className="size-slider-track">
        {!small && <span className="size-slider-range" style={across(range)} />}
        {target && <span className="size-slider-target" style={across(target)} />}
        {at !== null && <span className="size-slider-dot" style={{ left: `${at}%` }} />}
      </span>
    </span>
  );
}

/** The slider with its headline and what its two marks mean. */
export function SizePanel(props: { heading: ReactNode; sizes: Sizes; scale: number; held?: number; label?: string }) {
  const { heading, sizes, ...slider } = props;
  return (
    <section className="panel size-panel">
      <h2 className="type-title">{heading}</h2>
      <SizeSlider sizes={sizes} {...slider} />
      <p className="size-legend type-small">
        {sizes.target !== null && <Mark kind="target" name="Target" value={sizeLabel(sizes.target)} />}
        <Mark kind="range" name="Allowed" value={sizeSpan(sizes.min, sizes.max)} />
      </p>
    </section>
  );
}

function Mark({ kind, name, value }: { kind: "target" | "range"; name: string; value: ReactNode }) {
  return (
    <span>
      <span className={`size-legend-mark size-slider-${kind}`} aria-hidden="true" />
      <span className="tone-info">{name}</span> <span className="figure">{value}</span>
    </span>
  );
}

/** What a Profile takes for a Title: its file, or a show's average episode. Undefined with no running time to size by. */
export function sizesFor(got: TitleGetOutput, profile: ProfileSummary) {
  const show = isShow(got.title.kind);
  const files = heldSizes(got.media_files);
  const held = show ? averageOf(files) : files[0];
  const minutes = got.seasons.flatMap((group) => group.parts ?? []).map((part) => spanMinutes(part.running)).find((one) => one);
  const seconds = held?.seconds ?? (minutes ?? 0) * 60;
  // Another Profile's Levels are not the ones the file was judged by.
  const level = levelOf(profile.levels, profile.id === got.title.profile_id ? held : undefined);
  if (!level || seconds === 0) return undefined;
  const at = sizesAt(level, seconds);
  // An average is near, not exact.
  return { held, sizes: show && at.target !== null ? { ...at, target: Number(at.target.toPrecision(2)) } : at };
}

/** The size each Profile aims for on this Title, for its Preview. */
export function useAim(got: TitleGetOutput): (profileId: string) => string | undefined {
  const choices = useChoices();
  return (profileId) => {
    const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
    const target = profile && sizesFor(got, profile)?.sizes.target;
    return target ? sizeLabel(target) : undefined;
  };
}

/**
 * A Title's panel under the Profile it has or, once another is picked, that one: its file, or a show's average episode,
 * against that Profile's sizes. None where there is no running time or no Profile to size it by.
 */
export function TitleSizes({ got, profileId, wanted }: { got: TitleGetOutput; profileId: string | null; wanted: boolean }) {
  const choices = useChoices();
  const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
  const judged = profile && sizesFor(got, profile);
  if (!judged) return null;
  const { sizes, held } = judged;
  const show = isShow(got.title.kind);
  const size = held?.bytes;
  const heading = sizeHeading({ show, held: size, target: sizes.target, wanted });
  // Another Profile's target is not in force yet.
  const aim = profileId !== got.title.profile_id && sizes.target !== null ? sizeLabel(sizes.target) : undefined;
  return (
    <SizePanel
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
      label={size === undefined ? undefined : `${show ? "Average episode" : "This file"}, ${sizeLabel(size)}`}
    />
  );
}

/** A table row's slider: its file, or a season's average episode, under the Profile `profileId`; `own` is the one its files were judged by. */
export function SliderOf({ files, most, profileId, own }: { files: TitleFile[]; /** The largest file of its table. */ most: number; profileId: string | null; own: string | null }) {
  const choices = useChoices();
  const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
  const held = averageOf(heldSizes(files));
  const level = profile && held && levelOf(profile.levels, profileId === own ? held : undefined);
  if (!level || !held) return null;
  const sizes = sizesAt(level, held.seconds);
  return <SizeSlider small sizes={sizes} scale={rowScale(sizes, most)} held={held.bytes} />;
}
