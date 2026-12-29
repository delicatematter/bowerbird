// A menu with a sample beside each choice. Drawn by the page, because not every browser styles a <select>'s own list.
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { menuStep } from "./menu-step";

export type SampleChoice = { value: string; word: string; /** Before the word, as quiet as the sample. */ lead?: string; sample?: string; group: string };

export function SampleMenu({ label, empty, value, choices, onPick }: { label: string; /** Shown while nothing is picked. */ empty: string; value: string; choices: SampleChoice[]; onPick: (value: string) => void }) {
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(-1);
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  const picked = choices.findIndex((one) => one.value === value);

  const show = () => {
    setAt(picked);
    setOpen(true);
  };
  const pick = (index: number) => {
    setOpen(false);
    const one = choices[index];
    if (one && one.value !== value) onPick(one.value);
  };
  const move = (index: number) => {
    setAt(index);
    document.getElementById(`${id}-${index}`)?.scrollIntoView({ block: "nearest" });
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const { key } = event;
    if (!open) {
      if (!["Enter", " ", "ArrowDown", "ArrowUp"].includes(key)) return;
      event.preventDefault();
      return show();
    }
    if (key === "Tab") return setOpen(false);
    const to = menuStep(key, at, choices.map((one) => one.word));
    if (to !== undefined) move(to);
    else if (key === "Enter" || key === " ") pick(at);
    else if (key === "Escape") setOpen(false);
    else return;
    // Escape closes the menu and not its dialog.
    event.preventDefault();
  };

  return (
    <>
      <div
        ref={box}
        className="sample-menu"
        role="combobox"
        tabIndex={0}
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-activedescendant={open && at >= 0 ? `${id}-${at}` : undefined}
        onClick={() => (open ? setOpen(false) : show())}
        onKeyDown={onKeyDown}
        onBlur={() => setOpen(false)}
      >
        {choices[picked]?.word ?? empty}
      </div>
      {open && <SampleList id={id} label={label} box={box} choices={choices} at={at} picked={picked} onAt={setAt} onPick={pick} onClose={() => setOpen(false)} />}
    </>
  );
}

/** The open list under `box`, its choices under their groups' heads. `at`: the lit one, -1 for none. */
export function SampleList(props: {
  id: string;
  label: string;
  box: RefObject<HTMLElement | null>;
  choices: SampleChoice[];
  at: number;
  picked?: number;
  /** A first line that cannot be picked. The list is then as tall as its lines. */
  hint?: string;
  onAt: (index: number) => void;
  onPick: (index: number) => void;
  onClose: () => void;
}) {
  const { id, label, box, choices, at, picked, hint, onAt, onPick } = props;
  const list = useRef<HTMLDivElement>(null);
  const onClose = useEffectEvent(props.onClose);
  const shown = choices.map((one) => one.value).join();

  // Over everything, so the dialog's scroll box does not cut it: under the box, or above where it does not fit and that side has more room.
  useLayoutEffect(() => {
    if (!box.current || !list.current) return;
    const menu = list.current;
    if (!menu.matches(":popover-open")) menu.showPopover();
    // Measured anew where the choices changed.
    menu.style.maxHeight = "";
    menu.classList.remove("above");
    const from = box.current.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: wanted } = menu;
    const gap = parseFloat(getComputedStyle(menu).marginTop);
    const [over, under] = [from.top - gap, window.innerHeight - from.bottom - gap];
    const above = wanted > under && over > under;
    const height = Math.min(wanted, above ? over : under);
    menu.style.maxHeight = `${height}px`;
    menu.classList.toggle("above", above);
    menu.style.top = `${above ? from.top - height : from.bottom}px`;
    menu.style.left = `${Math.max(0, Math.min(from.left, document.documentElement.clientWidth - width))}px`;
    menu.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [box, shown]);

  useEffect(() => {
    const away = (event: Event) => {
      const target = event.target as Node;
      if (!list.current?.contains(target) && !box.current?.contains(target)) onClose();
    };
    const resized = () => onClose();
    document.addEventListener("pointerdown", away);
    document.addEventListener("scroll", away, true);
    window.addEventListener("resize", resized);
    return () => {
      document.removeEventListener("pointerdown", away);
      document.removeEventListener("scroll", away, true);
      window.removeEventListener("resize", resized);
    };
  }, [box]);

  return (
    // A press in the list leaves the focus, and so the keys, on the box.
    <div ref={list} id={id} className={hint ? "sample-list whole" : "sample-list"} popover="manual" role="listbox" aria-label={label} onMouseDown={(event) => event.preventDefault()}>
      {hint && (
        <div className="sample-hint" aria-hidden="true">
          {hint}
        </div>
      )}
      {[...new Set(choices.map((one) => one.group))].map((group) => (
        <div key={group} role="group" aria-label={group}>
          <div className="sample-group" aria-hidden="true">
            {group}
          </div>
          {choices.map(
            (one, index) =>
              one.group === group && (
                <div key={one.value} id={`${id}-${index}`} className={index === at ? "sample-row at" : "sample-row"} role="option" aria-selected={index === picked} onPointerMove={() => onAt(index)} onClick={() => onPick(index)}>
                  <div>
                    {one.lead && <span className="tone-info">{one.lead} </span>}
                    {one.word}
                  </div>
                  {one.sample && <span>{one.sample}</span>}
                </div>
              ),
          )}
        </div>
      ))}
    </div>
  );
}
