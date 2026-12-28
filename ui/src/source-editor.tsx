// Rhai as text, its lines numbered: an Adapter's code and an Automation's.

/** `marks`: what is wrong at a line, whose number then turns red. */
export function SourceEditor(props: { text: string; marks: Map<number, string[]>; changed: boolean; onChange: (text: string) => void }) {
  const lines = props.text.split("\n");
  return (
    <div className={`source-editor${props.changed ? " changed" : ""}`}>
      <ol className="source-gutter" aria-hidden="true">
        {lines.map((_, index) => {
          const said = props.marks.get(index + 1);
          return (
            <li key={index} className={said ? "problem" : undefined} data-line={index + 1} title={said?.join("\n")}>
              {index + 1}
            </li>
          );
        })}
      </ol>
      <textarea aria-label="source" spellCheck={false} wrap="off" rows={lines.length} value={props.text} onChange={(event) => props.onChange(event.target.value)} />
    </div>
  );
}
