// A Title found by its name as typed: Fitting's search box.
import { useEffect, useState } from "react";
import { call } from "./api";
import { namedChoice } from "./fields";
import type { Title, TitleListOutput } from "./types";
import { nameAndYear } from "./words";

/** A Title as its field and suggestions read it. */
export const titleWords = (title: Title) => nameAndYear(title.name, title.year);

/** The Titles whose name holds `typed`, as the Library lists them; the newest typing's answer wins. `waiting`: the lookup for `typed` has not answered, so `offered` is the one for an earlier typing. `held`: only Titles with a file. */
export function useTitlesLookup(typed: string, held?: true) {
  const [offered, setOffered] = useState<Title[]>([]);
  const [answered, setAnswered] = useState("");
  // A picked or pasted label's "(2017)" is in no Title's name.
  const name = typed.trim().replace(/\s*\(\d{4}\)$/, "");
  useEffect(() => {
    if (!name) return setOffered([]);
    let current = true;
    const answer = (titles: Title[]) => {
      if (!current) return;
      setOffered(titles);
      setAnswered(name);
    };
    call<TitleListOutput>("title_list", { name, held: held ?? null, limit: 20 }).then(
      (page) => answer(page.items.map((item) => item.title)),
      () => answer([]),
    );
    return () => {
      current = false;
    };
  }, [name, held]);
  return { offered, waiting: name !== "" && answered !== name };
}

export const titleNamed = (typed: string, offered: Title[]) => namedChoice(typed, offered, (title) => [titleWords(title), title.name]);
