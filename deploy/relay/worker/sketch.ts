/** A HyperLogLog sketch: how many distinct strings it was given, to about 1.6%, in 4,096 bytes.
 * It keeps no string, and none can be read back from it. */
const INDEX_BITS = 12;
const REGISTERS = 1 << INDEX_BITS;

export class Sketch {
  readonly #registers: Uint8Array;

  constructor(registers = new Uint8Array(REGISTERS)) {
    this.#registers = registers;
  }

  /** Whether it changed: a string given before never changes it. */
  add(text: string): boolean {
    const [first, second] = hash(text);
    const register = first >>> (32 - INDEX_BITS);
    const rank = Math.clz32(second) + 1;
    if (rank <= this.#registers[register]) return false;
    this.#registers[register] = rank;
    return true;
  }

  count(): number {
    let sum = 0;
    let empty = 0;
    for (const rank of this.#registers) {
      sum += 2 ** -rank;
      if (rank === 0) empty++;
    }
    const estimate = ((0.7213 / (1 + 1.079 / REGISTERS)) * REGISTERS ** 2) / sum;
    // Few strings leave registers empty, and counting those is then the closer estimate.
    const few = estimate <= 2.5 * REGISTERS && empty > 0;
    return Math.round(few ? REGISTERS * Math.log(REGISTERS / empty) : estimate);
  }

  /** The strings any of `sketches` was given, each once. */
  static union(sketches: Iterable<Sketch>): Sketch {
    const all = new Uint8Array(REGISTERS);
    for (const sketch of sketches) sketch.#registers.forEach((rank, i) => (all[i] = Math.max(all[i], rank)));
    return new Sketch(all);
  }

  toText(): string {
    return btoa(String.fromCharCode(...this.#registers));
  }

  static fromText(text: string): Sketch {
    return new Sketch(Uint8Array.from(atob(text), (c) => c.charCodeAt(0)));
  }
}

/** cyrb53's two well-mixed 32-bit halves. Stored sketches depend on it: a change miscounts one day. */
function hash(text: string): [number, number] {
  let a = 0xdeadbeef;
  let b = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    a = Math.imul(a ^ code, 2654435761);
    b = Math.imul(b ^ code, 1597334677);
  }
  a = Math.imul(a ^ (a >>> 16), 2246822507) ^ Math.imul(b ^ (b >>> 13), 3266489909);
  b = Math.imul(b ^ (b >>> 16), 2246822507) ^ Math.imul(a ^ (a >>> 13), 3266489909);
  return [a >>> 0, b >>> 0];
}
