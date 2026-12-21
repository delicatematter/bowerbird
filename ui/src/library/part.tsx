import type { ReactNode } from "react";

/** One sample under its name and import; `wide`, the name stands above it. */
export function Part({ name, from, wide, children }: { name: string; from: string; wide?: boolean; children: ReactNode }) {
  return (
    <div className={wide ? "part wide" : "part"}>
      <div className="part-head">
        <span className="type-control tone-primary">{name}</span>
        <code className="type-code tone-info">{from}</code>
      </div>
      <div className="part-body">{children}</div>
    </div>
  );
}

/** `bare`: no panel around parts that draw their own, which would lose their edges in it. */
export function Section({ title, bare, children }: { title: string; bare?: boolean; children: ReactNode }) {
  return (
    <section className={bare ? "parts" : "panel parts"}>
      <h2>{title}</h2>
      {children}
    </section>
  );
}
