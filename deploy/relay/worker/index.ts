import { DurableObject } from "cloudflare:workers";
import { IDLE_MS, OneContainer, PORT, type Keys } from "./container.ts";
import type { Env as Forward } from "./forward.ts";
import { forwarded, prepare, record, stats } from "./installs.ts";

export { default } from "./forward.ts";

type Env = Forward & Keys;

export class Relay extends DurableObject<Env> {
  readonly #one: OneContainer;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    prepare(ctx.storage.sql);
    this.#one = new OneContainer(ctx.container, ctx.storage.kv, { TMDB_TOKEN: env.TMDB_TOKEN, TVDB_KEY: env.TVDB_KEY });
    // A Durable Object restarted by a deploy starts without the timeout.
    if (ctx.container.running) {
      void ctx.blockConcurrencyWhile(() => ctx.container.setInactivityTimeout(IDLE_MS));
    }
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/stats") return stats(this.ctx.storage.sql, Date.now());
    record(this.ctx.storage.sql, request.headers, Date.now());
    await this.#one.running();
    return this.ctx.container.getTcpPort(PORT).fetch(forwarded(request, `http://relay${url.pathname}${url.search}`));
  }
}
