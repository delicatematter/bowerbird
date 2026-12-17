// Runs only on an edge miss: Workers Cache answers repeats before this code.

/** The one relay. Its budgets toward TMDB and TheTVDB live in its memory, so a second copy would double them. */
export const INSTANCE = "relay";

type Stub = { fetch(request: Request): Promise<Response> };
export type Env = { RELAY: { getByName(name: string): Stub } };

export default {
  fetch(request: Request, env: Env): Promise<Response> {
    return env.RELAY.getByName(INSTANCE).fetch(request);
  },
};
