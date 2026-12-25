// How far something is, in one of three styles. Where each goes: docs/design-language.md, rule 41.
import type { CSSProperties, ReactNode } from "react";
import { FilmStrip, Reels } from "./film";
import type { Frame } from "./frames";

type ProgressProps = {
  style?: "thin" | "film" | "reel";
  /** Done so far, of `total`. Unset while it runs and nobody knows how far it is. */
  value?: number;
  /** Unset: `value` is a share. */
  total?: number;
  /** The words beside it. A page that says them in its own place leaves them out; a reel has them always, since half wound its two reels look alike. */
  label?: ReactNode;
  /** `thin`: how much of `total` the Library holds already, drawn before `value`. */
  held?: number;
  /** `thin`: it waits. */
  queued?: boolean;
  /** `film`: one frame for each episode, and `value` fills those being fetched. Unset: ten frames. */
  frames?: Frame[];
};

export function Progress({ style = "thin", value, total = 1, label, held = 0, queued, frames }: ProgressProps) {
  const of = (part: number) => (total > 0 ? Math.min(1, part / total) : 0);
  const share = value === undefined ? undefined : of(value);
  const drawing =
    style === "reel" ? <Reels share={share ?? 0} /> : style === "film" ? frames ? <Frames frames={frames} share={share} /> : <FilmStrip share={share} /> : <Bar held={of(held)} share={share ?? 1} queued={queued} />;
  if (label === undefined) return drawing;
  return (
    <span className={`progress progress-${style}`} role={style === "film" ? "status" : undefined}>
      {drawing}
      <span className="figure">{label}</span>
    </span>
  );
}

function Bar({ held, share, queued }: { held: number; share: number; queued?: boolean }) {
  const mark = queued ? "queued" : "fetching";
  return (
    <div className="bar" data-mark="track" aria-hidden="true">
      {held > 0 && <div className="bar-fill" data-mark="held" style={{ width: `${held * 100}%` }} />}
      {share > 0 && <div className={`bar-fill ${mark}`} data-mark={mark} style={{ width: `${Math.min(share, 1 - held) * 100}%` }} />}
    </div>
  );
}

function Frames({ frames, share }: { frames: Frame[]; share?: number }) {
  return (
    <span className="frames" data-mark="track" aria-hidden="true">
      {frames.map((frame, at) => (
        <i
          key={at}
          className={`frame-${frame}`}
          data-mark={frame}
          style={frame === "fetching" && share !== undefined ? ({ "--done": `${share * 100}%` } as CSSProperties) : undefined}
        />
      ))}
    </span>
  );
}
