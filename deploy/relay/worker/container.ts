export const PORT = 8080;
/** The relay's private listener: `POST /run`. */
export const METRICS_PORT = 9090;
/** `store_url` in cloudflare.toml. Not in any DNS: the container's calls to it come to the Worker. */
export const STORE_HOST = "store.relay";
/** Asleep after 10 idle minutes; a wake takes 1 to 3 seconds by Cloudflare's docs, 8 measured cold. */
export const IDLE_MS = 10 * 60_000;
/** The relay finishes answers in flight within its `request_timeout_secs` of 30 on SIGTERM. */
const DRAIN_MS = 40_000;
const READY_TRIES = 100;
const READY_PAUSE_MS = 200;
const SIGTERM = 15;
/** Where the Durable Object keeps the hash of the keys the running container was started with. */
const STARTED_WITH = "started_with";

type Port = { fetch(input: string, init?: RequestInit): Promise<Response> };
/** The part of a Durable Object's `ctx.container` used here. */
export type Container = {
  readonly running: boolean;
  readonly images: Record<string, string>;
  start(options: { image: string; instance: "lite"; enableInternet: boolean; env: Record<string, string> }): void;
  inspect(): Promise<{ image: string } | null>;
  monitor(): Promise<void>;
  destroy(): Promise<void>;
  signal(signo: number): void;
  getTcpPort(port: number): Port;
  setInactivityTimeout(durationMs: number): Promise<void>;
};
/** The part of a Durable Object's `ctx.storage.kv` used here; it survives a deploy and the container's sleep. */
export type Kv = { get(key: string): unknown; put(key: string, value: string): void };
/** The Worker secrets the container gets as its environment at start. */
export type Keys = { TMDB_TOKEN: string; TVDB_KEY: string };

/** The one relay container: started on a miss, replaced when a deploy brings a new image or new keys. */
export class OneContainer {
  #starting: Promise<void> | undefined;
  readonly #container: Container;
  readonly #kv: Kv;
  readonly #keys: Keys;
  readonly #beforeStart: () => Promise<void>;

  /** `beforeStart` sets up what lasts only until the container stops. */
  constructor(container: Container, kv: Kv, keys: Keys, beforeStart: () => Promise<void>) {
    this.#container = container;
    this.#kv = kv;
    this.#keys = keys;
    this.#beforeStart = beforeStart;
  }

  /** Resolves once the container answers. Concurrent misses share one start. */
  running(): Promise<void> {
    this.#starting ??= this.#start().finally(() => (this.#starting = undefined));
    return this.#starting;
  }

  async #start(): Promise<void> {
    const container = this.#container;
    const image = container.images.relay;
    const keys = await hash(this.#keys);
    // Empty while a container is still starting.
    const info = await container.inspect();
    const newImage = info !== null && info.image !== "" && info.image !== image;
    // A secret put gives the Worker the new key at once, but the container keeps the env it started with.
    const newKeys = container.running && this.#kv.get(STARTED_WITH) !== keys;
    if (newImage || newKeys) await this.#drain();
    if (container.running) return;
    await this.#beforeStart();
    container.start({ image, instance: "lite", enableInternet: true, env: { ...this.#keys } });
    this.#kv.put(STARTED_WITH, keys);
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
    const container = this.#container;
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
    const port = this.#container.getTcpPort(PORT);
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

/** SHA-256 of the keys, so storage never holds one. */
async function hash(keys: Keys): Promise<string> {
  const bytes = new TextEncoder().encode(JSON.stringify([keys.TMDB_TOKEN, keys.TVDB_KEY]));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join("");
}
