// Loads the demo library into a new folder and prints how to start Bowerbird on it.
//   node docs/demo/load.mjs <new folder> [--app <binary>]
// Needs `pnpm -C ui install && pnpm -C ui build`, then `cargo build`.
import { existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { FOLDERS, NOWHERE, WHO, startApp, writeSettings } from "./app.mjs";
import { seed, writeConfig } from "./seed.mjs";

const { values, positionals } = parseArgs({ allowPositionals: true, options: { app: { type: "string", default: join(import.meta.dirname, "../../target/debug/bowerbird") } } });
if (positionals.length !== 1) throw new Error("name one new folder: node docs/demo/load.mjs <new folder>");
const folder = resolve(positionals[0]);
if (existsSync(folder)) throw new Error(`${folder} exists already: name a new one`);
const binary = resolve(values.app);
const media = join(folder, "media");

// The first start makes the database and the account.
await (await startApp(binary, folder)).stop();
writeConfig(join(folder, "state"), media, {});
seed(join(folder, "state/bowerbird.db"), media);
// The Titles are made up, so no metadata service is asked about them.
writeSettings(folder, { server: { mode: "active", listen: "127.0.0.1:7980" }, metadata: { relay_url: NOWHERE } });

console.log(`Start it:\n  ${[binary, ...FOLDERS.flatMap((name) => [`--${name}-folder`, join(folder, name)])].map((word) => (/^[\w./-]+$/.test(word) ? word : `'${word.replaceAll("'", "'\\''")}'`)).join(" ")}\nThen open http://127.0.0.1:7980 and sign in as ${WHO.email} with the password "${WHO.password}".`);
