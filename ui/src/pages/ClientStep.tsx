// Setup's Download client step: Connect tests the client with what is typed, and Next saves that once it answered.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import type { Asked } from "../button";
import { Loading, announceChange, useLoad } from "../common";
import { DraftProvider, useDraft } from "../fields";
import { Refusals } from "../form";
import { clientFilled } from "../import-offers";
import { enterStays } from "../modal";
import { isConnected } from "../onboarding";
import { StepButtons, useStepNext } from "../step-buttons";
import type { DownloadListOutput } from "../types";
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
      <Client {...props} />
    </DraftProvider>
  );
}

function Client({ shown, onNext, skip }: Props) {
  const next = useStepNext(onNext);
  const draft = useDraft();
  const [answer, setAnswer] = useState<Asked>();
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
        <ClientConnect shown={shown} onMark={setAnswer} />
        {/* A client that does not answer says so above already. */}
        {!(shown?.error && draft.failed?.kind === "unavailable") && <Refusals />}
      </form>
      <StepButtons next={next} now={{ given: isConnected({ answer }) }} onNext={() => next.press(apply)} skip={skip} />
    </>
  );
}
