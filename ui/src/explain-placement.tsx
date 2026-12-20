// Explain on Settings > Storage (#2946): one fixed example that ships with the binary, never the Library. The Rust test
// `the_explain_example_lands_where_it_is_drawn` runs the real placement over `placement-example.json`.
import { useState, type CSSProperties } from "react";
import { KindMark } from "./common";
import EXAMPLE from "./placement-example.json";
import { capitalized, everyOther, EXPLAIN_COLUMNS } from "./words";
import { kindsWord } from "./placement-rules";
import type { Kind, PlacementRule } from "./types";

type Example = {
  library: { media_paths: { id: string; path: string; placement?: PlacementRule[] }[]; default_for_films: string; default_for_shows: string };
  titles: { kind: Kind; name: string; year: number; tags: string[]; media_path: string; folder: string }[];
};

const { library, titles: TITLES } = EXAMPLE as Example;
const MEDIA_PATHS = library.media_paths;

/** The rules in the order they are tried: each Media path's, top to bottom, then each Kind's default. */
const RULES = [
  ...MEDIA_PATHS.flatMap((media_path) =>
    (media_path.placement ?? []).map((rule) => ({
      words: `${capitalized(kindsWord(rule.kind))} tagged ${(rule.tags ?? []).join(", ")}`,
      media_path: media_path.id,
    })),
  ),
  { words: everyOther("film"), media_path: library.default_for_films },
  { words: everyOther("show"), media_path: library.default_for_shows },
];

type Title = Example["titles"][number];

// In the example each Media path has one rule, so a Title's Media path names its rule.
const ruleOf = (title: Title) => RULES.findIndex((rule) => rule.media_path === title.media_path);
const pathOf = (title: Title) => MEDIA_PATHS.findIndex((media_path) => media_path.id === title.media_path);

/** The lines between two columns: one per Title, from row `from` to row `to`. */
function Lines({ pairs, lit }: { pairs: [number, number][]; lit?: number }) {
  const row = 100 / TITLES.length;
  return (
    <svg className="explain-lines" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
      {pairs.map(([from, to], index) => (
        <line
          key={index}
          className={index === lit ? "lit" : undefined}
          x1="0"
          y1={(from + 0.5) * row}
          x2="100"
          y2={(to + 0.5) * row}
          vectorEffect="non-scaling-stroke"
        />
      ))}
    </svg>
  );
}

export function ExplainPanel() {
  const [lit, setLit] = useState<number>();
  const litTitle = lit === undefined ? undefined : TITLES[lit];
  const on = (index: number) => ({ onMouseEnter: () => setLit(index), onMouseLeave: () => setLit(undefined) });
  return (
    <section className="panel explain" aria-label="Explain">
      <div className="panel-head">
        <h2>Explain</h2>
      </div>
      <div className="explain-picture" style={{ "--rows": TITLES.length } as CSSProperties}>
        <span className="explain-col-head">{EXPLAIN_COLUMNS.title}</span>
        <span />
        <span className="explain-col-head">{EXPLAIN_COLUMNS.rule}</span>
        <span />
        <span className="explain-col-head">{EXPLAIN_COLUMNS.media_path}</span>
        <ul className="explain-col">
          {TITLES.map((title, index) => (
            <li key={title.name} className={index === lit ? "explain-row lit" : "explain-row"} data-title={title.name} {...on(index)}>
              <span className="explain-title-line">
                <KindMark kind={title.kind} />
                <b>{title.name}</b> <span className="figure muted">{title.year}</span>
              </span>
              <span className="explain-tags">{title.tags.join(" ")}</span>
            </li>
          ))}
        </ul>
        <Lines pairs={TITLES.map((title, index) => [index, ruleOf(title)])} lit={lit} />
        <ol className="explain-col">
          {RULES.map((rule, index) => (
            <li key={rule.words} className={litTitle && ruleOf(litTitle) === index ? "explain-row lit" : "explain-row"} data-rule={index + 1}>
              <span className="explain-title-line">
                <span className="figure muted">{index + 1}</span>
                {rule.words}
              </span>
            </li>
          ))}
        </ol>
        <Lines pairs={TITLES.map((title) => [ruleOf(title), pathOf(title)])} lit={lit} />
        <ul className="explain-col">
          {MEDIA_PATHS.map((media_path, index) => {
            const title = TITLES.find((title) => pathOf(title) === index);
            return (
              <li key={media_path.id} className={litTitle && pathOf(litTitle) === index ? "explain-row lit" : "explain-row"} data-media-path={media_path.id}>
                <b className="row-name">{media_path.id}</b>
                <code className="path">{title?.folder ?? media_path.path}</code>
              </li>
            );
          })}
        </ul>
      </div>
    </section>
  );
}
