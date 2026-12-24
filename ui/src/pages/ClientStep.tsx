// Setup's Download client step: Next saves what is typed and goes on once the client answers.
import { useEffect, useRef, type ReactNode } from "react";
import { call } from "../api";
import { Loading, announceChange, useLoad } from "../common";
import { DraftProvider, useDraft } from "../fields";
import { Refusals } from "../form";
import { clientFilled } from "../import-offers";
import { enterStays } from "../modal";
import { StepButtons, useStepNext } from "../step-buttons";
import type { DownloadListOutput } from "../types";
import { at } from "../tree";
import { DOWNLOAD_CLIENT_NAME } from "../words";
import { ClientConnect, type useClientState } from "./Downloads";
import { importRunChanged, loadImport } from "./ImportStep";
import { SettingValues, useSettings } from "./SettingsBlocks";

const URL_KEY = "qbittorrent.url";
const SIGN_IN = [URL_KEY, "qbittorrent.username", "qbittorrent.password", "qbittorrent.api_key"];

type Props = { shown: ReturnType<typeof useClientState>; onNext: () => void; skip: ReactNode };

export function ClientStep(props: Props) {
  const settings = useSettings();
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const next = useStepNext(props.onNext);
  if (settings.status === "loading" || imported.status === "loading")
    return (
      <>
        <Loading />
        <StepButtons next={next} now={{ given: false }} onNext={() => undefined} skip={props.skip} />
      </>
    );
  const offers = imported.status === "ready" ? imported.value.offers : undefined;
  return (
    <DraftProvider inHead onSaved={() => undefined} suggested={settings.status === "ready" ? clientFilled(offers, settings.value.values) : undefined}>
      <Client {...props} url={settings.status === "ready" ? at(settings.value.values, URL_KEY) : undefined} />
    </DraftProvider>
  );
}

function Client({ shown, url, onNext, skip }: Props & { /** As saved. */ url: unknown }) {
  const next = useStepNext(onNext);
  const draft = useDraft();
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => form.current?.querySelector("input")?.focus(), []);
  const apply = async () => {
    if (draft.changes > 0 && !(await draft.save(true))) return false;
    const { client } = await call<DownloadListOutput>("download_list", { limit: 1 });
    announceChange();
    return client === "ready";
  };
  return (
    <>
      <form noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()} ref={form}>
        <SettingValues page="downloads" title={DOWNLOAD_CLIENT_NAME} only={SIGN_IN} needs={[URL_KEY]} />
        <ClientConnect shown={shown} />
        {/* A client that does not answer says so above already. */}
        {!(shown?.error && draft.failed?.kind === "unavailable") && <Refusals />}
      </form>
      <StepButtons next={next} now={{ given: String(draft.settings[URL_KEY] ?? url ?? "").trim() !== "" }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}
