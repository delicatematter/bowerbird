# Design principles

How the pages of Bowerbird look and read, the heaviest principle first. Each one is the reason behind several rules in [design-language.md](design-language.md) and [components.md](components.md). Use those for the details, and use this page where they have no answer. Cite a principle by its label, like D3.

## D1. Same thing, same way

The same thing looks, reads and sits the same on every page.

- **Means:** Setup and Settings use the same media paths table. Every Save button shows its progress in the same way. A fault fixed on one page is fixed on every page that has it.
- **Not:** A new part, word or color for something that already has one. An exception with no written reason.

## D2. Only what helps you act

Text or a number earns its place when a person can do something with it.

- **Means:** A tracker's own page says a fault in words, and the check beside its Connect says that it works. A `?` holds the tip, and a key that explains itself has none. A dismissed question leaves the page.
- **Not:** A label that says all is well, except in a State column, where an empty cell reads as unknown. A sentence that repeats what the page already shows. A disclaimer.

## D3. Everything shown is real

Every value, state and button on a page has working code and true data behind it.

- **Means:** A progress bar moves with the work it stands for. The tuner ranks real releases. Compare shows choices Bowerbird really made.
- **Not:** A mock, a placeholder that looks finished, or a made-up value where the real one is not known.

## D4. Plain words

A page says what a thing is in words anyone understands.

- **Means:** A failed sign-in reads Unauthorized. Time units are the short words secs, mins, hrs and days, as in 26 secs ago and 3 days, and sizes keep MB and GB. Events and setting keys keep their exact name, because there the exact name is the clear one.
- **Not:** Jargon, a unit cut to one letter, code names for reasons, or details of how Bowerbird is built.

## D5. Facts, not prose

A decision is explained by a fixed line and the facts behind it.

- **Means:** A replacement reads "Higher score: 541 → 712" over a table of your file and the new file. The same reason has the same words on every page. An automation shows its own fields.
- **Not:** A generated sentence that describes what something does. A score with no sign of what it is compared to.

## D6. Dense and clear

A page shows a lot in little space and stays easy to understand.

- **Means:** Rows and elements have little padding and spacing around them. Related things stand close, and a gap parts the groups. Fields line up.
- **Not:** Density through more controls or a more complex page. A squeezed table. Dead space beside a list.

## D7. Simple case first

A page starts with the one choice most people make, and shows more only when it is needed.

- **Means:** With one media path there is no Tags column and no order to set. An automation opens as a form, and its code is one click away. A feature that is off shows only its switch.
- **Not:** Two features side by side on one page. A setup that asks everyone what only a complex library needs.

## D8. Controls say what they do

A button's words name the one thing it does.

- **Means:** The button reads Add tracker, not Add and not a plus sign. A button that cannot act yet is off: Next stays off until the step is valid. A row that opens can be clicked anywhere on it, and it lights up under the pointer.
- **Not:** An icon with no word, except the signs everyone knows: Reset and the bin. A button that does more than its name says. A button that can be pressed and does nothing.

## D9. Answers in place

The result of an action shows where the action was taken.

- **Means:** Connect shows a spinner, then a check or a cross beside it. A refused value says why under its own field and holds Save. A new row in the list is the news that it was added.
- **Not:** A message that pops up over the page. An error at the top for a field further down. An error's message behind a question mark.

## D10. Nothing jumps

What is on the page stays where it is while you look at it or use it.

- **Means:** A finished scan stays for two seconds before it folds. Posters appear once and do not reshuffle. A dialog keeps its height while it calculates.
- **Not:** Text that appears above what you are reading. A hover that moves or resizes its neighbors.

## D11. One style per meaning

Each color belongs to a named style that stands for one meaning, and every page reuses that style.

- **Means:** Orange is the one style for a change not yet applied, wherever a change shows. A page takes its parts and styles from [components.md](components.md) and [design-language.md](design-language.md) before it makes a new one. The color of a switch that is on is a design decision, made once as a style.
- **Not:** A color used on its own, outside a style. A new style, part or layout for something that already has one. Color as decoration.

## D12. Laptop first, phones work

Pages are designed for a 14 or 15 inch laptop. On a phone every page works, and it does not have to look good.

- **Means:** Every page looks good at 1512 and 1728 pixels wide. The main content shows without scrolling. On a phone every action can be reached and used.
- **Not:** A fix for a narrow window that changes the laptop look. A page or action that cannot be used on a phone. Extra work to polish phones.
