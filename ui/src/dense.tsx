// The dense layout (#2660), dense.css: a full-width page under the top menu with no Settings side list, its bars on
// top and a footer always in view. The Tuner (#2658) uses it.
import type { ReactNode } from "react";

export function DenseLayout(props: { label: string; bars: ReactNode; foot: ReactNode; children: ReactNode }) {
  return (
    <section className="dense" aria-label={props.label}>
      {props.bars}
      {props.children}
      <footer className="dense-foot">{props.foot}</footer>
    </section>
  );
}
