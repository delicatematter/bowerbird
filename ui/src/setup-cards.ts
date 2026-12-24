// The cards setup's Scan step shows once its scans ended. Kept apart from the page so node --test can import it without JSX.

type Card = { title: { id: string; poster?: string | null } };

const plain = <T extends Card>(card: T): T => ({ ...card, title: { ...card.title, poster: null } });

/**
 * `pick` is asked once, and its order stands. Each card is looked up when it has no poster, then waits until that is
 * drawn. One with none, or not ready by `late`, is plain. Two that turn out to be one Title are one card.
 */
export async function cardsOnce<T extends Card>(on: { pick: () => Promise<T[]>; lookUp: (card: T) => Promise<T>; drawn: (card: T) => Promise<unknown>; late: Promise<unknown> }): Promise<T[]> {
  const picked = await on.pick();
  const ready = async (card: T) => {
    const now = card.title.poster ? card : await on.lookUp(card);
    if (!now.title.poster) return now;
    return on.drawn(now).then(
      () => now,
      () => plain(now),
    );
  };
  const cards = await Promise.all(picked.map((card) => Promise.race([ready(card).catch(() => plain(card)), on.late.then(() => plain(card))])));
  return cards.filter((card, at) => cards.findIndex((one) => one.title.id === card.title.id) === at);
}
