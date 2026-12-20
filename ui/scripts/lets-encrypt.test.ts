// pnpm test
// #2665: Settings > Advanced draws `auth.lets_encrypt` behind a switch that is off and disabled while the DNS name is unset,
// and shows the certificate's state word, its expiry and, once failed, the reason.
// Mutations: the switch enabled with no DNS name fails the disabled test; the expiry left out fails the Active test; the
// reason shown in every state fails the Active test.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createElement, type ComponentType } from "react";
import type { CertificateState, Field, User } from "../src/types.ts";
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
      field("auth.lets_encrypt", "text", { nullable: true }),
    ],
  }),
];

const ADA: User = { id: "usr_ada", email: "ada@example.com", display_name: "Ada", password: true, added_at: "2026-01-02T03:04:05Z" };

const answers = (auth: Record<string, unknown>, certificate: CertificateState): Answers => ({
  settings_get: { fields: FIELDS, values: { auth }, origins: {}, restarting: false },
  config_list: { kinds: [] },
  config_schema: { fields: {}, kinds: {} },
  secret_list: { secrets: [] },
  system_info: { version: "0.1.0", commit: "unknown", install_id: "made-up-install", certificate },
  "/auth/session": { setup_needed: false, oidc: null, user: ADA },
  settings_save: { change: "1 setting", config: [], errors: [], restarting: false, secrets: [], settings: [] },
});

const open = (auth: Record<string, unknown>, certificate: CertificateState) =>
  mount(() => createElement(SettingsSubpage, { page: "advanced", user: ADA, onChanged: () => {} }), "/settings/advanced", answers(auth, certificate));
const leSwitch = (page: Awaited<ReturnType<typeof open>>) => page.find("Use auth.lets_encrypt", "button") as HTMLButtonElement;
const certificate = (page: Awaited<ReturnType<typeof open>>) => (page.findAll((element) => element.matches("[data-key='certificate']"))[0] as HTMLElement).textContent;
const NAME = "https://bowerbird.example.com";

test("without the DNS name the switch is off and cannot turn on", async () => {
  const page = await open({}, { state: "off" });
  assert.equal(leSwitch(page).getAttribute("aria-checked"), "false");
  assert.equal(leSwitch(page).disabled, true);
  assert.equal(certificate(page), "CertificateOff");
});

test("with the DNS name, checking it saves the email typed", async () => {
  const page = await open({ public_url: NAME }, { state: "off" });
  assert.equal(leSwitch(page).disabled, false);
  await page.click(leSwitch(page));
  const box = page.findAll((element) => element.matches("[data-key='auth.lets_encrypt'] input"))[0] as HTMLInputElement;
  await page.type(box, "you@example.com");
  await page.click(page.find("Save", "button"));
  const saved = calls.filter((call) => call.name === "settings_save").map((call) => call.args.values);
  assert.deepEqual(saved, [{ "auth.lets_encrypt": "you@example.com" }]);
});

test("Active shows its expiry and no reason", async () => {
  const page = await open({ public_url: NAME, lets_encrypt: "you@example.com" }, { state: "active", expires_at: "2027-04-01T12:00:00Z" });
  assert.equal(leSwitch(page).getAttribute("aria-checked"), "true");
  assert.match(certificate(page) ?? "", /^CertificateActive 1 Apr 2027, \d\d:\d\d$/);
});

test("Failed shows the reason", async () => {
  const page = await open({ public_url: NAME, lets_encrypt: "you@example.com" }, { state: "failed", reason: "Connection refused" });
  assert.equal(certificate(page), "CertificateFailedReasonConnection refused");
});
