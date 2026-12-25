// A card's colors, each its poster's main color: a show's two plates (the agreed Shade mock), and the panel under the pointer.

export type Plates = { back: string; middle: string; panel: string };

/** OKLab lightness of the back and middle plate, one step darker than the mock's 0.28 and 0.38. */
const BACK_L = 0.24;
const MIDDLE_L = 0.34;
/** The panel behind a card under the pointer: between the plates, dark enough for `--error` words. */
const PANEL_L = 0.29;

const WIDTH = 60;
const HEIGHT = 90;

/** Pixels are averaged only with those of a like hue, because two strong colors average to gray. */
const HUES = 8;

/**
 * The plates from a poster's RGBA pixels: the average color of the hue with the most color in it, each pixel
 * weighted by its chroma. Near-black and near-white count 0.3, so a dark ground loses to the art.
 */
export function platesOf(rgba: ArrayLike<number>): Plates {
  const hues = Array.from({ length: HUES }, () => ({ a: 0, b: 0, weight: 0 }));
  for (let i = 0; i < rgba.length; i += 4) {
    const [l, a, b] = oklab(rgba[i], rgba[i + 1], rgba[i + 2]);
    const weight = (Math.hypot(a, b) + 0.015) * (l < 0.15 || l > 0.95 ? 0.3 : 1);
    const sum = hues[(Math.round((Math.atan2(b, a) / (2 * Math.PI)) * HUES) + HUES) % HUES];
    sum.a += a * weight;
    sum.b += b * weight;
    sum.weight += weight;
  }
  const main = hues.reduce((most, one) => (Math.hypot(one.a, one.b) > Math.hypot(most.a, most.b) ? one : most));
  const chroma = Math.hypot(main.a, main.b) / main.weight;
  const hue = Math.atan2(main.b, main.a);
  return {
    back: fit(BACK_L, Math.min(chroma * 0.7, 0.06), hue),
    middle: fit(MIDDLE_L, Math.min(chroma * 0.85, 0.08), hue),
    panel: fit(PANEL_L, Math.min(chroma * 0.8, 0.07), hue),
  };
}

// --- OKLab ---

const linear = (c: number) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);

/** Lightness, a and b. */
function oklab(r8: number, g8: number, b8: number): [number, number, number] {
  const [r, g, b] = [linear(r8), linear(g8), linear(b8)];
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [L, A, B];
}

function linearRgb(L: number, C: number, H: number): [number, number, number] {
  const a = C * Math.cos(H);
  const b = C * Math.sin(H);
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

/** The color at lightness `L` and hue `H` in radians, chroma lowered in 0.005 steps until it is in sRGB. */
function fit(L: number, C: number, H: number): string {
  for (; C > 0; C -= 0.005) {
    const rgb = linearRgb(L, C, H);
    if (rgb.every((x) => x >= -0.001 && x <= 1.001)) return hex(rgb);
  }
  return hex(linearRgb(L, 0, H));
}

const known = new Map<string, Promise<Plates | undefined>>();

/** A poster's colors, read once per address; undefined when it does not load, so they stay gray. */
export function platesFor(url: string): Promise<Plates | undefined> {
  let plates = known.get(url);
  if (!plates) {
    plates = new Promise((done) => {
      const image = new Image();
      // Both poster hosts answer CORS, which a canvas needs to read the pixels back.
      image.crossOrigin = "anonymous";
      image.onerror = () => done(undefined);
      image.onload = () => {
        const context = Object.assign(document.createElement("canvas"), { width: WIDTH, height: HEIGHT }).getContext("2d");
        if (!context) return done(undefined);
        context.imageSmoothingQuality = "high";
        context.drawImage(image, 0, 0, WIDTH, HEIGHT);
        try {
          done(platesOf(context.getImageData(0, 0, WIDTH, HEIGHT).data));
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
