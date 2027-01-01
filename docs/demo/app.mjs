// Starts the built app on a free port, with folders of its own, reaching nothing outside this machine.
import { spawn } from "node:child_process";
import { mkdirSync, openSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join } from "node:path";

const freePort = () =>
  new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });

export const FOLDERS = ["state", "secrets", "cache", "key"];
/** Nothing answers here. */
export const NOWHERE = "http://127.0.0.1:9";
export const WHO = { email: "robin@example.com", display_name: "Robin", password: "a made-up demo password" };

/** Writes `state/config/<name>.yaml`; JSON is YAML too. */
export function writeConfig(folder, name, items) {
  mkdirSync(join(folder, "state/config"), { recursive: true });
  writeFileSync(join(folder, `state/config/${name}.yaml`), JSON.stringify({ version: 1, ...items }, null, 2));
}

export async function startApp(binary, folder, settings) {
  for (const name of FOLDERS) mkdirSync(join(folder, name), { recursive: true });
  if (settings) writeConfig(folder, "settings", settings);
  const port = await freePort();
  const log = openSync(join(folder, "log"), "a");
  const child = spawn(binary, FOLDERS.flatMap((name) => [`--${name}-folder`, join(folder, name)]), {
    stdio: ["ignore", log, log],
    env: { PATH: process.env.PATH, HOME: folder, BOWERBIRD_SERVER__LISTEN: `127.0.0.1:${port}`, BOWERBIRD_METADATA__RELAY_URL: NOWHERE, HTTP_PROXY: NOWHERE, HTTPS_PROXY: NOWHERE, NO_PROXY: "127.0.0.1" },
  });
  const gone = new Promise((done) => child.once("exit", done));
  process.once("exit", () => child.kill());
  const url = `http://127.0.0.1:${port}`;
  const post = async (path, body, session) => {
    const answer = await fetch(url + path, { method: "POST", headers: { "content-type": "application/json", ...(session && { authorization: `Bearer ${session}` }) }, body: JSON.stringify(body) });
    const said = await answer.json();
    if (!answer.ok) throw new Error(`${path}: ${JSON.stringify(said)}`);
    return said;
  };
  for (let i = 0; ; i++) {
    if (await fetch(`${url}/auth/session`).then((r) => r.ok, () => false)) break;
    if (i > 100 || child.exitCode !== null) throw new Error(`the app did not start: see ${join(folder, "log")}`);
    await new Promise((next) => setTimeout(next, 100));
  }
  const { setup } = await (await fetch(`${url}/auth/session`)).json();
  const { session } = setup ? await post("/auth/setup", WHO) : await post("/auth/sign-in", { email: WHO.email, password: WHO.password });
  return {
    url,
    session,
    call: (operation, input = {}) => post(`/api/v1/operations/${operation}`, input, session),
    stop: () => (child.kill("SIGTERM"), gone),
  };
}
