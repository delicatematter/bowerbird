import { DurableObject, WorkerEntrypoint } from "cloudflare:workers";
import { Answers, type Purge } from "./answers.ts";
import { IDLE_MS, METRICS_PORT, OneContainer, PORT, STORE_HOST, type Keys } from "./container.ts";
import { type Db, feedback, FEEDBACK_PATH, forget } from "./feedback.ts";
import { forward, INSTANCE } from "./forward.ts";
import { forwarded, Installs } from "./installs.ts";
import { PURGE_MS, round, RUN_LIMIT_MS } from "./rounds.ts";

type Env = Keys & { RELAY: DurableObjectNamespace<Relay>; FEEDBACK: Db };

export default class extends WorkerEntrypoint<Env> {
  fetch(request: Request): Promise<Response> {
    if (new URL(request.url).pathname === FEEDBACK_PATH) return feedback(request, this.env.FEEDBACK, Date.now());
    return forward(request, this.env);
  }

  /** `triggers` in wrangler.jsonc: once a day. */
  scheduled(): Promise<void> {
    return forget(this.env.FEEDBACK, Date.now());
  }

  /** Here, not in the Durable Object: a purge reaches only the copies of the entrypoint that calls it. */
  purge(options: Parameters<Purge>[0]): ReturnType<Purge> {
    return this.ctx.cache.purge(options);
  }
}

/** `http://store.relay` as the container sees it. No address outside the container reaches it. */
export class RelayStore extends WorkerEntrypoint<Env> {
  async fetch(request: Request): Promise<Response> {
    return this.env.RELAY.getByName(INSTANCE).store(new URL(request.url).pathname, await request.arrayBuffer());
  }
}

export class Relay extends DurableObject<Env> {
  readonly #one: OneContainer;
  readonly #installs: Installs;
  readonly #answers: Answers;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    this.#installs = new Installs(ctx.storage.sql, Date.now());
    this.#answers = new Answers(ctx.storage.sql);
    const reachStore = () => ctx.container.interceptOutboundHttp(STORE_HOST, ctx.exports.RelayStore);
    this.#one = new OneContainer(ctx.container, ctx.storage.kv, { TMDB_TOKEN: env.TMDB_TOKEN, TVDB_KEY: env.TVDB_KEY }, reachStore);
    void ctx.blockConcurrencyWhile(async () => {
      // A Durable Object restarted by a deploy starts without the timeout, and the container
      // still reaches the store through the Worker before it.
      if (ctx.container.running) {
        await ctx.container.setInactivityTimeout(IDLE_MS);
        await reachStore();
      }
      if ((await ctx.storage.getAlarm()) === null) await ctx.storage.setAlarm(Date.now() + PURGE_MS);
    });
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

  store(path: string, body: ArrayBuffer): Response {
    return this.#answers.answer(path, body);
  }

  async alarm(): Promise<void> {
    const purge: Purge = (options) => this.ctx.exports.default.purge(options);
    await round(this.#answers, this.ctx.storage.kv, purge, () => this.#run(), (at) => this.ctx.storage.setAlarm(at), Date.now);
  }

  /** Wakes the container, which holds the source keys, to read the change feeds. */
  async #run(): Promise<void> {
    await this.#one.running();
    const ran = await this.ctx.container.getTcpPort(METRICS_PORT).fetch("http://relay/run", { method: "POST", signal: AbortSignal.timeout(RUN_LIMIT_MS) });
    // The relay's own log says what failed; the next run reads it again.
    if (!ran.ok) console.error("the feed run answered", ran.status, await ran.text());
  }
}
