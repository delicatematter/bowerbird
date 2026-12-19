/** Where Chrome lives on a Mac. */
export const CHROME = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";

/**
 * Every Chrome start passes these. macOS Chrome copies its app bundle (about 2,500 files) at each
 * start and removes the copy only on a clean exit; the harness kills Chrome (#2804). Chrome honors
 * only the last `--disable-features`: add to this one, never pass a second.
 */
export const CHROME_ARGS = ["--headless=new", "--no-first-run", "--hide-scrollbars", "--disable-features=MacAppCodeSignClone"];

/**
 * An expression for the page: its width and the elements past the right edge, innermost first:
 * what to fix. Not against `innerWidth`: a phone zooms out to fit a wide page, and `innerWidth`
 * grows with it.
 */
export const OVERFLOW = (width) => `(() => {
  // Past the edge, or text spilling out of its own box (a long name that does not wrap).
  const out = [...document.querySelectorAll('body *')].filter((el) => el.getBoundingClientRect().right > ${width} + 1 ||
    (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).overflowX === 'visible' && el.clientWidth > 0));
  const leaves = out.filter((el) => !out.some((other) => other !== el && el.contains(other)));
  return { width: document.documentElement.scrollWidth, culprits: leaves.slice(0, 5).map((el) =>
    \`\${el.tagName.toLowerCase()}\${el.className && typeof el.className === 'string' ? '.' + el.className.trim().split(/\\s+/).join('.') : ''} "\${(el.textContent ?? '').trim().slice(0, 40)}" right \${Math.round(el.getBoundingClientRect().right)}\`) };
})()`;
