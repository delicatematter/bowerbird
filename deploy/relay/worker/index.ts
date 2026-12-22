import { DurableObject } from "cloudflare:workers";
import { IDLE_MS, OneContainer, PORT, type Keys } from "./container.ts";
import type { Env as Forward } from "./forward.ts";
import { forwarded, Installs } from "./installs.ts";

export { default } from "./forward.ts";

type Env = Forward & Keys;

export class Relay extends DurableObject<Env> {
  readonly #one: OneContainer;
  readonly #installs: Installs;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.#installs = new Installs(ctx.storage.sql, Date.now());
    this.#one = new OneContainer(ctx.container, ctx.storage.kv, { TMDB_TOKEN: env.TMDB_TOKEN, TVDB_KEY: env.TVDB_KEY });
    // A Durable Object restarted by a deploy starts without the timeout.
    if (ctx.container.running) {
      void ctx.blockConcurrencyWhile(() => ctx.container.setInactivityTimeout(IDLE_MS));
    }
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    await this.#one.running();
    const answer = await this.ctx.container.getTcpPort(PORT).fetch(forwarded(request, `http://relay${url.pathname}${url.search}`));
    // Refused or failed: not an install in use.
    if (answer.status < 400) {
      try {
        this.#installs.count(request.headers, Date.now());
      } catch (error) {
        // The client still gets its answer.
        console.error("counting installs", error);
      }
    }
    return answer;
  }
}
