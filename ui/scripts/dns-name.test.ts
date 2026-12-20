// pnpm test
// #2681: Settings > Advanced draws `auth.public_url`, the DNS name, behind a switch that is off while it is unset and stays
// on while OIDC is on; the OIDC settings show `Redirect URL`, the DNS name and `/sign-in`, with Copy.
// Mutations: the switch writing nothing on off fails the reset test; the switch enabled with OIDC set fails the
// disabled test; a trailing slash kept in the address fails the Redirect URL test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { Field, User } from "../src/types.ts";
import { calls, done, load, mount, type Answers } from "./page.ts";

after(done);

type Subpage = ComponentType<{ page: string; user: User; onChanged: () => void }>;
const { SettingsSubpage } = await load<{ SettingsSubpage: Subpage }>("pages/Settings.tsx");

const field = (key: string, shape: Field["shape"], more: Partial<Field> = {}): Field =>
  ({ key, shape, nullable: false, required: false, default: null, choices: [], fields: [], item: null, pinned: null, restarts: null, expects: "text", ...more }) as Field;

const FIELDS = [
  field("auth", "group", {
    fields: [
      field("auth.public_url", "text", { nullable: true, restarts: "Built once at start" }),
      field("auth.password", "group", { fields: [field("auth.password.enabled", "switch", { default: true })] }),
      field("auth.oidc", "group", {
        nullable: true,
        restarts: "Built once at start",
        fields: [field("auth.oidc.enabled", "switch", { default: true }), field("auth.oidc.issuer", "text", { required: true })],
      }),
      field("auth.token_lifetime", "span", { default: "90d" }),
    ],
  }),
];

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };

const answers = (auth: Record<string, unknown>): Answers => ({
  settings_get: { fields: FIELDS, values: { auth }, origins: Object.fromEntries(Object.keys(auth).filter((key) => key !== "token_lifetime").map((key) => [`auth.${key}`, "file settings.yaml"])), restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  system_info: { version: "0.1.0", commit: "unknown", install_id: "made-up-install", certificate: { state: "off" } },
  "/auth/session": { setup_needed: false, oidc: null, user: ADA },
  user_list: { users: [ADA] },
  token_list: { tokens: [], mcp_url: null },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const open = (page: string, auth: Record<string, unknown>) =>
  mount(() => createElement(SettingsSubpage, { page, user: ADA, onChanged: () => {} }), `/settings/${page}`, answers(auth));
const dnsSwitch = (page: Awaited<ReturnType<typeof open>>) => page.find("Use auth.public_url", "button");
const saved = () => calls.filter((call) => call.name === "settings_save").map((call) => call.args);

test("the DNS name is off while unset, and checking it shows its box and saves what is typed", async () => {
  const page = await open("advanced", { token_lifetime: "90d" });
  assert.equal(dnsSwitch(page).getAttribute("aria-checked"), "false");
  assert.equal(page.findAll((element) => element.matches("[data-key='auth.public_url'] input")).length, 0);
  await page.click(dnsSwitch(page));
  const box = page.findAll((element) => element.matches("[data-key='auth.public_url'] input"))[0] as HTMLInputElement;
  await page.type(box, "https://bowerbird.example");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved().map((save) => save.values), [{ "auth.public_url": "https://bowerbird.example" }]);
});

test("unchecking a set DNS name resets it", async () => {
  const page = await open("advanced", { public_url: "https://bowerbird.example" });
  assert.equal(dnsSwitch(page).getAttribute("aria-checked"), "true");
  await page.click(dnsSwitch(page));
  assert.equal(dnsSwitch(page).getAttribute("aria-checked"), "false");
  await page.click(page.find("Save", "button"));
  assert.deepEqual(saved().map((save) => save.reset), [["auth.public_url"]]);
});

test("with OIDC set the DNS name cannot be unchecked", async () => {
  const page = await open("advanced", { public_url: "https://bowerbird.example", oidc: { issuer: "https://id.example" } });
  assert.equal((dnsSwitch(page) as HTMLButtonElement).disabled, true);
});

test("the OIDC settings show the Redirect URL as the DNS name and /sign-in, and Copy copies it", async () => {
  const before = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  const written: string[] = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (text: string) => void written.push(text) } });
  try {
    const page = await open("account", { public_url: "https://bowerbird.example/", oidc: { issuer: "https://id.example" } });
    const row = page.find("Redirect URL", "span").closest(".field") as HTMLElement;
    assert.equal(row.querySelector(".pinned-value")?.textContent, "https://bowerbird.example/sign-in");
    await page.click(row.querySelector("button") as HTMLElement);
    assert.deepEqual(written, ["https://bowerbird.example/sign-in"]);
  } finally {
    if (before) Object.defineProperty(navigator, "clipboard", before);
    else delete (navigator as { clipboard?: Clipboard }).clipboard;
  }
});

test("the DNS name is not drawn on the Sign-in page", async () => {
  const page = await open("account", { public_url: "https://bowerbird.example" });
  assert.equal(page.findAll((element) => element.dataset.key === "auth.public_url").length, 0);
});
