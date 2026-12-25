// The names and sizes of the demo's files and Releases, worked out from library.json.

const SOURCES = { web_dl: "WEB-DL", blu_ray: "BluRay", tv: "HDTV" };
const SOUNDS = { eac3: "DDP5.1", truehd: "TrueHD.7.1", dts_hd_ma: "DTS-HD.MA.5.1", aac: "AAC2.0" };
const LIGHT = { dolby_vision_hdr10: "DV.HDR", hdr10: "HDR" };
const CODECS = { h264: "H.264", h265: "H.265" };
const GROUPS = ["FERN", "KITE", "OWL"];
const CLIP = { h264: "AVC", h265: "HEVC" };

export const dotted = (words) => words.normalize("NFKD").replace(/&/g, "and").replace(/['’,]/g, "").replace(/[^A-Za-z0-9]+/g, ".").replace(/^\.|\.$/g, "");
export const code = (season, number) => `S${String(season).padStart(2, "0")}${number === undefined ? "" : `E${String(number).padStart(2, "0")}`}`;

/** `Salt.Ledger.2022.2160p.WEB-DL.DDP5.1.DV.HDR.H.265-KITE` */
export const releaseName = (title, file, part = title.kind === "film" ? title.year : undefined, group = GROUPS[title.name.length % GROUPS.length]) =>
  [dotted(title.name), part, file.resolution, SOURCES[file.source], file.modifier === "remux" && "REMUX", SOUNDS[file.audio], LIGHT[file.hdr], (file.modifier ? CLIP : CODECS)[file.codec]].filter(Boolean).join(".") + `-${group}`;

/** Bytes for `minutes` at the file's GB an hour. */
export const bytesOf = (file, minutes) => Math.round((file.gb_per_hour * 1e9 * minutes) / 60);
