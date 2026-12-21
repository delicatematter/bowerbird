// A show card's two plates in its poster's main hue (the agreed Shade mock). The resize and
// quantize copy Pillow's, which drew the mock, so a poster gets the hue it had there.

export type Plates = { back: string; middle: string };

/** OKLab lightness of the back and middle plate, one step darker than the mock's 0.28 and 0.38. */
const BACK_L = 0.24;
const MIDDLE_L = 0.34;

const WIDTH = 60;
const HEIGHT = 90;
const COLORS = 10;

export function platesOf(rgba: ArrayLike<number>, width: number, height: number): Plates {
  const small = resize(rgba, width, height);
  const { chroma, hue } = mainColor(small);
  return { back: fit(BACK_L, Math.min(chroma * 0.7, 0.06), hue), middle: fit(MIDDLE_L, Math.min(chroma * 0.85, 0.08), hue) };
}

/** Weight is pixel count times chroma; near-black and near-white count 0.3, so a dark ground loses to the art. */
function mainColor(rgb: Uint8Array): { chroma: number; hue: number } {
  const { palette, counts } = quantize(rgb);
  const used = counts.flatMap((n, at) => (n > 0 ? [{ n, at }] : []));
  // Python's sorted getcolors; the stable weight sort keeps this order on ties.
  used.sort((a, b) => b.n - a.n || b.at - a.at);
  const colors = used.map(({ n, at }) => {
    const [l, c, h] = oklab(palette[at * 3], palette[at * 3 + 1], palette[at * 3 + 2]);
    return { c, h, w: n * (c + 0.015) * (l < 0.15 || l > 0.95 ? 0.3 : 1) };
  });
  colors.sort((a, b) => b.w - a.w);
  return { chroma: colors[0]?.c ?? 0, hue: colors[0]?.h ?? 0 };
}

// --- Pillow's bicubic resize (Resample.c), 8-bit fixed point ---

const PRECISION_BITS = 22;

function bicubic(x: number): number {
  const a = -0.5;
  x = Math.abs(x);
  if (x < 1) return ((a + 2) * x - (a + 3)) * x * x + 1;
  if (x < 2) return (((x - 5) * x + 8) * x - 4) * a;
  return 0;
}

/** Each output pixel's first input pixel and its integer weights. */
function coefficients(inSize: number, outSize: number): { start: number; weights: number[] }[] {
  const scale = inSize / outSize;
  const filterScale = Math.max(scale, 1);
  const support = 2 * filterScale;
  return Array.from({ length: outSize }, (_, xx) => {
    const center = (xx + 0.5) * scale;
    const start = Math.max(Math.trunc(center - support + 0.5), 0);
    const end = Math.min(Math.trunc(center + support + 0.5), inSize);
    const raw = Array.from({ length: end - start }, (_, x) => bicubic((x + start - center + 0.5) / filterScale));
    const sum = raw.reduce((s, w) => s + w, 0);
    const weights = raw.map((w) => {
      const k = (sum !== 0 ? w / sum : w) * (1 << PRECISION_BITS);
      return Math.trunc(k < 0 ? k - 0.5 : k + 0.5);
    });
    return { start, weights };
  });
}

const clip8 = (sum: number) => Math.min(255, Math.max(0, Math.floor(sum / (1 << PRECISION_BITS))));

/** One resample pass of RGB pixels along x or y. */
function pass(src: Uint8Array, inW: number, inH: number, outW: number, outH: number, horizontal: boolean): Uint8Array {
  const out = new Uint8Array(outW * outH * 3);
  const coeffs = horizontal ? coefficients(inW, outW) : coefficients(inH, outH);
  for (let y = 0; y < outH; y++) {
    for (let x = 0; x < outW; x++) {
      const { start, weights } = coeffs[horizontal ? x : y];
      for (let ch = 0; ch < 3; ch++) {
        let sum = 1 << (PRECISION_BITS - 1);
        for (let k = 0; k < weights.length; k++) {
          const at = horizontal ? (y * inW + start + k) * 3 : ((start + k) * inW + x) * 3;
          sum += src[at + ch] * weights[k];
        }
        out[(y * outW + x) * 3 + ch] = clip8(sum);
      }
    }
  }
  return out;
}

/** RGBA at any size to RGB at 60 x 90, as `Image.resize((60, 90))` does. */
function resize(rgba: ArrayLike<number>, w: number, h: number): Uint8Array {
  let rgb: Uint8Array = new Uint8Array(w * h * 3);
  for (let i = 0; i < w * h; i++) for (let ch = 0; ch < 3; ch++) rgb[i * 3 + ch] = rgba[i * 4 + ch];
  // Pillow runs the vertical pass first when the height shrinks more than twice what the width does.
  const horizontalFirst = !(h - HEIGHT > 0 && h - HEIGHT > (w - WIDTH) * 2);
  const horizontal = () => {
    if (w !== WIDTH) rgb = pass(rgb, w, h, WIDTH, h, true);
    w = WIDTH;
  };
  const vertical = () => {
    if (h !== HEIGHT) rgb = pass(rgb, w, h, w, HEIGHT, false);
    h = HEIGHT;
  };
  if (horizontalFirst) {
    horizontal();
    vertical();
  } else {
    vertical();
    horizontal();
  }
  return rgb;
}

// --- Pillow's median-cut quantize (Quant.c), kmeans off ---

type Entry = { rgb: [number, number, number]; count: number };
type Box = { entries: Entry[]; pixels: number; left?: Box; right?: Box };

const range = (entries: Entry[], ch: number) => {
  let lo = 255;
  let hi = 0;
  for (const e of entries) {
    lo = Math.min(lo, e.rgb[ch]);
    hi = Math.max(hi, e.rgb[ch]);
  }
  return hi - lo;
};

const volume = (box: Box) => (range(box.entries, 0) + 1) * (range(box.entries, 1) + 1) * (range(box.entries, 2) + 1);

/** Splits at the pixel median along the widest channel, luminance-weighted; ties at the median stay left. */
function split(box: Box): void {
  const f = [range(box.entries, 0) * 77, range(box.entries, 1) * 150, range(box.entries, 2) * 29];
  let axis = 0;
  for (let i = 1; i < 3; i++) if (f[axis] < f[i]) axis = i;
  const sorted = [...box.entries].sort((a, b) => b.rgb[axis] - a.rgb[axis]);
  let cut = 0;
  let left = 0;
  while (cut < sorted.length) {
    left += sorted[cut++].count;
    if (left * 2 > box.pixels) break;
  }
  if (cut < sorted.length) {
    const value = sorted[cut - 1].rgb[axis];
    while (cut < sorted.length && sorted[cut].rgb[axis] === value) cut++;
  }
  if (cut === sorted.length) {
    const value = sorted[sorted.length - 1].rgb[axis];
    while (cut > 0 && sorted[cut - 1].rgb[axis] === value) cut--;
  }
  const sum = (entries: Entry[]) => entries.reduce((s, e) => s + e.count, 0);
  box.left = { entries: sorted.slice(0, cut), pixels: sum(sorted.slice(0, cut)) };
  box.right = { entries: sorted.slice(cut), pixels: sum(sorted.slice(cut)) };
}

/** Pillow's binary max-heap on pixel count; its tie order picks which box splits. */
class Heap {
  private items: Box[] = [undefined as unknown as Box];
  get size() {
    return this.items.length - 1;
  }
  add(box: Box) {
    let k = this.items.length;
    this.items.push(box);
    while (k !== 1 && box.pixels - this.items[k >> 1].pixels > 0) {
      this.items[k] = this.items[k >> 1];
      k >>= 1;
    }
    this.items[k] = box;
  }
  remove(): Box | undefined {
    if (this.size === 0) return undefined;
    const top = this.items[1];
    const last = this.items.pop() as Box;
    const count = this.size;
    if (count === 0) return top;
    let k = 1;
    while (k * 2 <= count) {
      let l = k * 2;
      if (l < count && this.items[l].pixels - this.items[l + 1].pixels < 0) l++;
      if (last.pixels - this.items[l].pixels > 0) break;
      this.items[k] = this.items[l];
      k = l;
    }
    this.items[k] = last;
    return top;
  }
}

const distance = (a: ArrayLike<number>, ai: number, b: ArrayLike<number>, bi: number) =>
  (a[ai] - b[bi]) ** 2 + (a[ai + 1] - b[bi + 1]) ** 2 + (a[ai + 2] - b[bi + 2]) ** 2;

/** The palette, RGB triples, and how many pixels map to each entry. */
function quantize(rgb: Uint8Array): { palette: number[]; counts: number[] } {
  const histogram = new Map<number, Entry>();
  for (let i = 0; i < rgb.length; i += 3) {
    const key = (rgb[i] << 16) | (rgb[i + 1] << 8) | rgb[i + 2];
    const entry = histogram.get(key);
    if (entry) entry.count++;
    else histogram.set(key, { rgb: [rgb[i], rgb[i + 1], rgb[i + 2]], count: 1 });
  }
  const root: Box = { entries: [...histogram.values()], pixels: rgb.length / 3 };
  const heap = new Heap();
  heap.add(root);
  cut: for (let n = COLORS; --n > 0; ) {
    let box: Box | undefined;
    do {
      box = heap.remove();
      if (!box) break cut;
    } while (volume(box) === 1);
    split(box);
    heap.add(box.left as Box);
    heap.add(box.right as Box);
  }
  const leaves: Box[] = [];
  const walk = (box: Box): void => {
    if (box.left && box.right) {
      walk(box.left);
      walk(box.right);
    } else leaves.push(box);
  };
  walk(root);
  const boxOf = new Map<number, number>();
  const palette: number[] = [];
  leaves.forEach((leaf, at) => {
    let sum = [0, 0, 0];
    let pixels = 0;
    for (const e of leaf.entries) {
      boxOf.set((e.rgb[0] << 16) | (e.rgb[1] << 8) | e.rgb[2], at);
      sum = sum.map((s, ch) => s + e.rgb[ch] * e.count);
      pixels += e.count;
    }
    palette.push(...sum.map((s) => Math.trunc(0.5 + s / pixels)));
  });
  // Each color to the nearest entry, searched from its own box's entry out (map_image_pixels_from_median_box).
  const n = leaves.length;
  const order = Array.from({ length: n }, (_, i) =>
    Array.from({ length: n }, (_, j) => j).sort((a, b) => distance(palette, i * 3, palette, a * 3) - distance(palette, i * 3, palette, b * 3) || a - b),
  );
  const counts = new Array<number>(n).fill(0);
  for (const [key, e] of histogram) {
    const own = boxOf.get(key) as number;
    let best = distance(palette, own * 3, e.rgb, 0);
    let match = own;
    const reach = best * 4;
    for (const j of order[own]) {
      if (distance(palette, own * 3, palette, j * 3) > reach) break;
      const d = distance(palette, j * 3, e.rgb, 0);
      if (d < best) {
        best = d;
        match = j;
      }
    }
    counts[match] += e.count;
  }
  return { palette, counts };
}

// --- OKLab ---

const linear = (c: number) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

/** Lightness, chroma and hue in degrees. */
function oklab(r8: number, g8: number, b8: number): [number, number, number] {
  const [r, g, b] = [linear(r8), linear(g8), linear(b8)];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [L, Math.hypot(A, B), (((Math.atan2(B, A) * 180) / Math.PI) % 360 + 360) % 360];
}

function linearRgb(L: number, C: number, H: number): [number, number, number] {
  const a = C * Math.cos((H * Math.PI) / 180);
  const b = C * Math.sin((H * Math.PI) / 180);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

const hex = (rgb: number[]) =>
  "#" +
  rgb
    .map((x) => {
      x = Math.max(0, Math.min(1, x));
      const v = Math.round(255 * (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055));
      return v.toString(16).padStart(2, "0");
    })
    .join("");

/** The color at lightness `L` and hue `H`, chroma lowered in 0.005 steps until it is in sRGB. */
function fit(L: number, C: number, H: number): string {
  for (; C > 0; C -= 0.005) {
    const rgb = linearRgb(L, C, H);
    if (rgb.every((x) => x >= -0.001 && x <= 1.001)) return hex(rgb);
  }
  return hex(linearRgb(L, 0, H));
}

const known = new Map<string, Promise<Plates | undefined>>();

/** A poster's plates, read once per address; undefined when it does not load, so the plates stay gray. */
export function platesFor(url: string): Promise<Plates | undefined> {
  let plates = known.get(url);
  if (!plates) {
    plates = new Promise((done) => {
      const image = new Image();
      // Both poster hosts answer CORS, which a canvas needs to read the pixels back.
      image.crossOrigin = "anonymous";
      image.onerror = () => done(undefined);
      image.onload = () => {
        const { naturalWidth: w, naturalHeight: h } = image;
        const context = Object.assign(document.createElement("canvas"), { width: w, height: h }).getContext("2d");
        if (!context || w === 0 || h === 0) return done(undefined);
        context.drawImage(image, 0, 0);
        try {
          done(platesOf(context.getImageData(0, 0, w, h).data, w, h));
        } catch {
          done(undefined);
        }
      };
      image.src = url;
    });
    known.set(url, plates);
  }
  return plates;
}
