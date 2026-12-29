// The Add Tag box of an Automation: a Tag is typed, or picked from a list that offers the facts too.
import { useId, useRef, useState, type KeyboardEvent } from "react";
import { tagFactsFor } from "./conditions";
import { menuStep } from "./menu-step";
import { SampleList, type SampleChoice } from "./sample-menu";

const TAGS = "Tags";

export function TagMenu(props: {
  label: string;
  typed: string;
  /** The known Tags that fit what is typed. */
  tags: string[];
  /** The facts already added. */
  held: string[];
  invalid?: boolean;
  onType: (typed: string) => void;
  /** Adds what is typed. */
  onEnter: () => void;
  onTag: (tag: string) => void;
  onFact: (fact: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(-1);
  const box = useRef<HTMLInputElement>(null);
  const id = useId();
  const choices: SampleChoice[] = [
    ...props.tags.map((tag) => ({ value: tag, word: tag, group: TAGS })),
    ...tagFactsFor(props.typed, props.held).map(({ fact, word, sample }) => ({ value: fact, lead: "its", word, sample, group: "From the film or show" })),
  ];
  const listed = open && choices.length > 0;
  const show = () => {
    setAt(-1);
    setOpen(true);
  };
  const pick = (index: number) => {
    const one = choices[index];
    setOpen(false);
    if (one) (one.group === TAGS ? props.onTag : props.onFact)(one.value);
  };
  const onKeyDown = (event: KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    const { key } = event;
    if (key === "Enter") {
      if (listed && at >= 0) pick(at);
      else {
        setOpen(false);
        props.onEnter();
      }
    } else if (key === "ArrowDown" || key === "ArrowUp") {
      if (!listed) show();
      const to = listed ? (menuStep(key, at, choices.map((one) => one.word)) ?? 0) : 0;
      setAt(to);
      document.getElementById(`${id}-${to}`)?.scrollIntoView({ block: "nearest" });
    } else if (key === "Escape" && listed) setOpen(false);
    else return;
    event.preventDefault();
  };
  return (
    <>
      <input
        ref={box}
        type="text"
        role="combobox"
        autoComplete="off"
        aria-label={props.label}
        aria-autocomplete="list"
        aria-haspopup="listbox"
        aria-expanded={listed}
        aria-controls={listed ? id : undefined}
        aria-activedescendant={listed && at >= 0 ? `${id}-${at}` : undefined}
        aria-invalid={props.invalid || undefined}
        placeholder={props.label}
        value={props.typed}
        onChange={(event) => {
          props.onType(event.target.value);
          show();
        }}
        onClick={() => !open && show()}
        onKeyDown={onKeyDown}
        onBlur={() => setOpen(false)}
      />
      {listed && <SampleList id={id} label={props.label} box={box} choices={choices} at={at} hint="Type your tag or choose" onAt={setAt} onPick={pick} onClose={() => setOpen(false)} />}
    </>
  );
}
