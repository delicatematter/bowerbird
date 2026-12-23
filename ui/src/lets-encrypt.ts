// `server.lets_encrypt.enabled` as the page draws and drafts it. No runtime imports, so `node --test` runs its test.

const set = (email: unknown) => typeof email === "string" && email !== "";

/** The switch as stored. Without one, an email is on: an older build stored the email alone. */
export const storedOn = (enabled: unknown, email: unknown) => (typeof enabled === "boolean" ? enabled : set(email));

/** What a turn of the switch drafts: what is stored, so nothing is pending, unless an email left in the draft would then read as on. */
export const turned = (on: boolean, stored: { enabled: unknown; email: unknown }, email: unknown): unknown =>
  on === storedOn(stored.enabled, stored.email) && (on || !set(email)) ? stored.enabled : on;
