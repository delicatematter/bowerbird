import { useState } from "react";
import { ButtonLink } from "./button";
import type { DiffBlock } from "./diff";
import { countOf } from "./words";

/** Lines of one block shown before the rest is asked for. */
const LINES_SHOWN = 16;

const TONES = { "−": "tone-error", "+": "tone-success", "…": "tone-info" } as const;

/** What the lines of each sign are, said once over them. */
type Sides = { "−": string; "+": string };

/** What a change did: each field's name over its lines gone and new. `about` leads each name. */
export function Diff({ blocks, about, sides }: { blocks: DiffBlock[]; about?: string; sides?: Sides }) {
  if (blocks.length === 0) return null;
  return (
    <div className="diff">
      {sides && (["−", "+"] as const).map((sign) => <div key={sign} className={TONES[sign]}>{`${sign} ${sides[sign]}`}</div>)}
      {blocks.map((block, index) => (
        <Block key={index} block={block} about={about} />
      ))}
    </div>
  );
}

function Block({ block: { of, lines }, about }: { block: DiffBlock; about?: string }) {
  const [whole, setWhole] = useState(false);
  // A field's key has no space; the name of an entry of its list follows one.
  const [key, ...entry] = of.split(" ");
  const more = whole ? 0 : Math.max(0, lines.length - LINES_SHOWN);
  return (
    <div>
      <div className="tone-info">
        {about && `${about}, `}
        <code>{key}</code>
        {entry.length > 0 && ` ${entry.join(" ")}`}
        {lines.length === 0 && " changed"}
      </div>
      {lines.slice(0, lines.length - more).map(({ sign, text }, index) => (
        <div key={index} className={`type-code ${TONES[sign]}`}>
          {sign} {text}
        </div>
      ))}
      {more > 0 && (
        <ButtonLink onClick={() => setWhole(true)}>{countOf(more, "more line")}</ButtonLink>
      )}
    </div>
  );
}
