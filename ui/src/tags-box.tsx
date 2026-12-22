import { useId, type Ref } from "react";
import { tagSuggestions } from "./placement-rules";

/**
 * A box of Tags, split at commas, with the known ones offered as they are typed. It holds the text as typed; the
 * caller reads it with `tagsOf`. Enter asks for the next Tag and saves nothing.
 */
export function TagsBox(props: {
  label: string;
  /** What it reads while empty. */
  placeholder?: string;
  typed: string;
  known: string[];
  /** Left out of what is offered. */
  has?: (tag: string) => boolean;
  onType: (typed: string) => void;
  onEnter: () => void;
  ref?: Ref<HTMLInputElement>;
  autoFocus?: boolean;
  disabled?: boolean;
  invalid?: boolean;
}) {
  const list = useId();
  const offered = tagSuggestions(props.typed, props.known).filter((tag) => !props.has?.(tag));
  return (
    <>
      <input
        type="text"
        aria-label={props.label}
        placeholder={props.placeholder ?? "Tags"}
        ref={props.ref}
        autoFocus={props.autoFocus}
        list={list}
        value={props.typed}
        disabled={props.disabled}
        aria-invalid={props.invalid || undefined}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
          event.preventDefault();
          props.onEnter();
        }}
        onChange={(event) => props.onType(event.target.value)}
      />
      <datalist id={list}>
        {offered.map((tag) => (
          <option key={tag} value={tag} />
        ))}
      </datalist>
    </>
  );
}
