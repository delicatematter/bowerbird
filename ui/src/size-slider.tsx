// A file's size against its Profile's target and allowed range (docs/components.md, Size slider).
import { type CSSProperties, Fragment, type ReactNode } from "react";
import { useChoices } from "./common";
import { averageOf, heldSizes, levelOf, placedOn, scaleTo, sizesAt, type Sizes } from "./size-scale";
import type { TitleFile, TitleGetOutput } from "./types";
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

/**
 * A Title's panel under the Profile it has or, once another is picked, that one: its file, or a show's average episode,
 * against that Profile's sizes. None where there is no running time or no Profile to size it by.
 */
export function TitleSizes({ got, profileId, wanted }: { got: TitleGetOutput; profileId: string | null; wanted: boolean }) {
  const choices = useChoices();
  const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
  if (!profile) return null;
  const show = isShow(got.title.kind);
  const files = heldSizes(got.media_files);
  const held = show ? averageOf(files) : files[0];
  const minutes = got.seasons.flatMap((group) => group.parts ?? []).map((part) => spanMinutes(part.running)).find((one) => one);
  const seconds = held?.seconds ?? (minutes ?? 0) * 60;
  // Another Profile's Levels are not the ones the file was judged by.
  const level = levelOf(profile.levels, profileId === got.title.profile_id ? held : undefined);
  if (!level || seconds === 0) return null;
  const at = sizesAt(level, seconds);
  // An average is near, not exact.
  const sizes = show && at.target !== null ? { ...at, target: Number(at.target.toPrecision(2)) } : at;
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
      scale={scaleTo([at], held && [held.bytes])}
      held={held?.bytes}
      label={size === undefined ? undefined : `${show ? "Average episode" : "This file"}, ${sizeLabel(size)}`}
    />
  );
}

/** A table row's slider: its file, or a season's average episode, under the Profile `profileId`; `own` is the one its files were judged by. */
export function SliderOf({ files, profileId, own }: { files: TitleFile[]; profileId: string | null; own: string | null }) {
  const choices = useChoices();
  const profile = choices.status === "ready" ? choices.value.profiles.find((one) => one.id === profileId) : undefined;
  const held = averageOf(heldSizes(files));
  const level = profile && held && levelOf(profile.levels, profileId === own ? held : undefined);
  if (!level || !held) return null;
  const sizes = sizesAt(level, held.seconds);
  return <SizeSlider small sizes={sizes} scale={scaleTo([sizes], [held.bytes])} held={held.bytes} />;
}
