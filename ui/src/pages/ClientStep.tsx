// Setup's Download client step: Connect tests the client with what is typed, and Next saves that once it answered.
import { useEffect, useRef, useState, type ReactNode } from "react";
import { call } from "../api";
import type { Asked } from "../button";
import { useClientSwitch } from "../client-switch";
import { Loading, announceChange, useLoad } from "../common";
import { DraftProvider, useDraft, useLeaveGuard } from "../fields";
import { Refusals } from "../form";
import { CLIENT_KEY, CLIENT_NAMES, pickedOnly, signInKeys } from "../download-client";
import { clientFilled } from "../import-offers";
import { enterStays } from "../modal";
import { isConnected } from "../onboarding";
import { StepButtons, useStepNext } from "../step-buttons";
import type { DownloadListOutput } from "../types";
import { ClientConnect, useChosenClient, type useClientState } from "./Downloads";
import { importRunChanged, loadImport } from "./ImportStep";
import { SettingValues, useSettings } from "./SettingsBlocks";

type Props = { shown: ReturnType<typeof useClientState>; onNext: () => void; skip: ReactNode };

export function ClientStep(props: Props) {
  const settings = useSettings();
  const imported = useLoad("import_get", loadImport, importRunChanged);
  const next = useStepNext(props.onNext);
  const values = settings.status === "ready" ? settings.value.values : undefined;
  const switching = useClientSwitch(values);
  if (settings.status === "loading" || imported.status === "loading")
    return (
      <>
        <Loading />
        <StepButtons next={next} now={{ given: false }} onNext={() => undefined} skip={props.skip} />
      </>
    );
  const offers = imported.status === "ready" ? imported.value.offers : undefined;
  return (
    <>
      <DraftProvider inHead onSaved={() => undefined} suggested={settings.status === "ready" ? clientFilled(offers, values) : undefined} only={pickedOnly(values)} ask={switching.ask}>
        <Client {...props} />
      </DraftProvider>
      {switching.dialog}
    </>
  );
}

function Client({ shown, onNext, skip }: Props) {
  const next = useStepNext(onNext);
  const draft = useDraft();
  const client = useChosenClient();
  const [answer, setAnswer] = useState<Asked>();
  const form = useRef<HTMLFormElement>(null);
  // Also with nothing typed: a check beside what the import filled in reads as kept.
  const guard = useLeaveGuard(!!answer?.ok && draft.changes > 0);
  const url = `${client}.url`;
  useEffect(() => form.current?.querySelector("input")?.focus(), []);
  const apply = async () => {
    if (draft.changes > 0) {
      if (draft.before && (await draft.before(() => undefined)) !== true) return false;
      if (!(await draft.save(true))) return false;
    }
    const { client } = await call<DownloadListOutput>("download_list", { limit: 1 });
    announceChange();
    return client === "ready";
  };
  return (
    <>
      {guard}
      <form noValidate onKeyDown={enterStays} onSubmit={(event) => event.preventDefault()} ref={form}>
        <SettingValues page="downloads" only={[CLIENT_KEY]} />
        <SettingValues page="downloads" title={CLIENT_NAMES[client]} only={signInKeys(client)} needs={[url]} />
        <ClientConnect shown={shown} onMark={setAnswer} />
        {/* A client that does not answer says so above already. */}
        {!(shown?.error && draft.failed?.kind === "unavailable") && <Refusals />}
      </form>
      <StepButtons next={next} now={{ given: isConnected({ answer }) }} onNext={() => next.press(apply)} note={draft.changes > 0 && <span className="changed-count">{draft.changes} changed</span>} skip={skip} />
    </>
  );
}
