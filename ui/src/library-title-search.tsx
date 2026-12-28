// The box that picks a Title of the Library: the Tuner's Fitting and an Automation's test.
import { useEffect, useId, useState } from "react";
import { FieldError } from "./fields";
import { titleNamed, titleWords, useTitlesLookup } from "./titles-named";
import type { Title } from "./types";

/** A Library Title by name; choosing one hands it on and empties the box. `held`: only one with a file. */
export function LibraryTitleSearch({ held, onPick }: { held?: true; onPick: (title: Title) => void }) {
  const [typed, setTyped] = useState("");
  const { offered, waiting } = useTitlesLookup(typed, held);
  // The text Enter was pressed on before its lookup answered.
  const [entered, setEntered] = useState<string>();
  const [unknown, setUnknown] = useState<string>();
  const list = useId();
  const pick = (text: string) => {
    const title = titleNamed(text, offered);
    if (!title) return false;
    onPick(title);
    setTyped("");
    return true;
  };
  useEffect(() => {
    if (entered === undefined || waiting) return;
    setEntered(undefined);
    if (!pick(entered)) setUnknown(entered);
  });
  return (
    <>
      <input
        type="search"
        aria-label="Add Title"
        placeholder="Add Title"
        list={list}
        value={typed}
        autoComplete="off"
        onChange={(event) => {
          setUnknown(undefined);
          // A choice from the list arrives as its whole label.
          if (offered.some((title) => titleWords(title) === event.target.value) && pick(event.target.value)) return;
          setEntered(undefined);
          setTyped(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            if (!typed.trim()) return;
            if (waiting) setEntered(typed);
            else if (!pick(typed)) setUnknown(typed);
          }
        }}
      />
      <datalist id={list}>
        {offered.map((title) => (
          <option key={title.id} value={titleWords(title)} />
        ))}
      </datalist>
      {unknown !== undefined && <FieldError aside role="alert">{`No Title named "${unknown}"`}</FieldError>}
    </>
  );
}
