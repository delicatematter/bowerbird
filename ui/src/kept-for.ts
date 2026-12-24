// What a tab keeps between pages belongs to one person on one install. A user's id is made with the install, so the
// first user of a new install is another person here, even with the same email.
const KEPT_FOR = "bowerbird.kept_for";

/** Called with who is signed in, before any page draws: drops what another user, or nobody signed in, leaves behind. */
export function keepFor(user: string | undefined, session: Pick<Storage, "getItem" | "setItem" | "clear">, forgetLoaded: () => void): void {
  if (user === undefined) return forgetLoaded();
  if (session.getItem(KEPT_FOR) === user) return;
  forgetLoaded();
  session.clear();
  session.setItem(KEPT_FOR, user);
}
