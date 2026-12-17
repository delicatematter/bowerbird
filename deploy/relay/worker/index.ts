import { DurableObject } from "cloudflare:workers";
import type { Env as Forward } from "./forward.ts";
import { forwarded, prepare, record, stats } from "./installs.ts";

export { default } from "./forward.ts";

type Env = Forward & { TMDB_TOKEN: string; TVDB_KEY: string };

const PORT = 8080;
/** Asleep after 10 idle minutes; a wake takes 1 to 3 seconds by Cloudflare's docs, 8 measured cold. */
const IDLE_MS = 10 * 60_000;
/** The relay finishes answers in flight within its `request_timeout_secs` of 30 on SIGTERM. */
const DRAIN_MS = 40_000;
const READY_TRIES = 100;
const READY_PAUSE_MS = 200;
const SIGTERM = 15;

/** The one relay container, started on the first miss and replaced when a deploy brings a new image. */
export class Relay extends DurableObject<Env> {
  #starting: Promise<void> | undefined;

  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    prepare(ctx.storage.sql);
    // A Durable Object restarted by a deploy starts without the timeout.
    if (ctx.container.running) {
      void ctx.blockConcurrencyWhile(() => ctx.container.setInactivityTimeout(IDLE_MS));
    }
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    if (url.pathname === "/stats") return stats(this.ctx.storage.sql, Date.now());
    record(this.ctx.storage.sql, request.headers, Date.now());
    // Concurrent misses share one start.
    this.#starting ??= this.#start().finally(() => (this.#starting = undefined));
    await this.#starting;
    return this.ctx.container.getTcpPort(PORT).fetch(forwarded(request, `http://relay${url.pathname}${url.search}`));
  }

  async #start(): Promise<void> {
    const container = this.ctx.container;
    const image = container.images.relay;
    // Empty while a container is still starting.
    const running = await container.inspect();
    if (running && running.image !== "" && running.image !== image) await this.#drain();
    if (container.running) return;
    container.start({
      image,
      instance: "lite",
      enableInternet: true,
      env: { TMDB_TOKEN: this.env.TMDB_TOKEN, TVDB_KEY: this.env.TVDB_KEY },
    });
    await container.setInactivityTimeout(IDLE_MS);
    try {
      await this.#ready();
    } catch (error) {
      // Left running, every later miss would skip the start and forward to a dead port.
      if (container.running) await container.destroy();
      throw error;
    }
  }

  async #drain(): Promise<void> {
    const container = this.ctx.container;
    container.signal(SIGTERM);
    let timer: ReturnType<typeof setTimeout> | undefined;
    await Promise.race([
      container.monitor().catch(() => undefined),
      new Promise((done) => (timer = setTimeout(done, DRAIN_MS))),
    ]);
    clearTimeout(timer);
    if (container.running) await container.destroy();
  }

  /** `start()` returns before the relay listens. */
  async #ready(): Promise<void> {
    const port = this.ctx.container.getTcpPort(PORT);
    for (let i = 0; i < READY_TRIES; i++) {
      try {
        const health = await port.fetch("http://relay/health", { signal: AbortSignal.timeout(1000) });
        await health.body?.cancel();
        if (health.ok) return;
      } catch {
        // Not listening yet.
      }
      await new Promise((done) => setTimeout(done, READY_PAUSE_MS));
    }
    throw new Error("the relay did not answer /health");
  }
}
