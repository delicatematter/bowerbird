// The one sender of settings_save.
// node --test runs this file, and node needs the extension on a runtime import.
import { ApiError, call } from "./api.ts";
import { joinedText } from "./free-text.ts";
import type { ClientTest, SaveFieldError, SettingsSaveInput, SettingsSaveOutput } from "./types";

/** A save that wrote nothing: what it refused, value by value. */
class SaveRefused extends ApiError {
  readonly errors: SaveFieldError[];
  constructor(errors: SaveFieldError[]) {
    super({ kind: "invalid_input", message: joinedText(errors.map((error) => error.message), "; ") });
    this.errors = errors;
  }
}

let last: Promise<unknown> = Promise.resolve();

/**
 * Saves settings, Config items and Secrets, all or nothing. A refusal is a normal answer on the wire; here it throws.
 * One save at a time: the server refuses one that another overtook, as when two Trackers' Connects are pressed.
 */
export async function saveSettings(input: SettingsSaveInput): Promise<SettingsSaveOutput> {
  const answer = last.then(() => call<SettingsSaveOutput>("settings_save", input));
  last = answer.catch(() => undefined);
  const saved = await answer;
  if (saved.errors.length > 0) throw new SaveRefused(saved.errors);
  return saved;
}

/**
 * For a control pressed many times, such as an order's arrows: `send` gets the first value at once, and after it the newest
 * alone, each with the one stored before it. `settle` follows the last. A failure drops the value that waits.
 */
export function lastWins<T>(send: (value: T, was: T) => Promise<unknown>, settle: () => Promise<unknown>): (value: T, was: T) => Promise<void> {
  let next: { value: T } | undefined;
  let running: Promise<void> | undefined;
  const run = async (was: T) => {
    try {
      while (next) {
        const { value } = next;
        next = undefined;
        await send(value, was);
        was = value;
        if (!next) await settle();
      }
    } finally {
      next = undefined;
      running = undefined;
    }
  };
  return (value, was) => {
    next = { value };
    return (running ??= run(was));
  };
}

/** Asks the download client with `input`'s values, and saves none. Out of the queue above: a slow client holds up no save. */
export async function testClient(input: SettingsSaveInput): Promise<ClientTest | undefined> {
  const { client, errors } = await call<SettingsSaveOutput>("settings_save", { ...input, test_client: true });
  if (errors.length > 0) throw new SaveRefused(errors);
  return client ?? undefined;
}

/** What a thrown save refused, for a form that shows each at its field; empty when it failed another way. */
export const refusedFields = (thrown: unknown): SaveFieldError[] => (thrown instanceof SaveRefused ? thrown.errors : []);

/** For a save's `catch`: what it refused, or the error thrown on when it failed another way. */
export const refusedFieldsOrThrow = (thrown: unknown): SaveFieldError[] => {
  const refused = refusedFields(thrown);
  if (refused.length === 0) throw thrown;
  return refused;
};

/** For a save's `catch`: gives `show` what was refused, and throws on. */
export const atFields = (show: (refused: SaveFieldError[]) => void) => (thrown: unknown): never => {
  show(refusedFields(thrown));
  throw thrown;
};
