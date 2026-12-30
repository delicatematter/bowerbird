// The public key that checks this install's webhooks, to download.
import { call } from "./api";
import { ButtonSecondary } from "./button";
import { ErrorBox, Loading, useLoad } from "./common";
import { download } from "./download";
import type { WebhookKeyGetOutput } from "./types";

export const useWebhookKey = () => useLoad("webhook_key_get", () => call<WebhookKeyGetOutput>("webhook_key_get", {}));

export function WebhookKey() {
  const key = useWebhookKey();
  if (key.status === "loading") return <Loading />;
  if (key.status === "failed") return <ErrorBox error={key.error} />;
  const { jwk, pem } = key.value;
  return (
    <>
      <ButtonSecondary label="Download the public key as PEM" onClick={() => download("bowerbird-webhook.pem", pem, "application/x-pem-file")}>
        Download PEM
      </ButtonSecondary>
      <ButtonSecondary label="Download the public key as JWK" onClick={() => download("bowerbird-webhook.jwk.json", `${JSON.stringify(jwk, null, 2)}\n`)}>
        Download JWK
      </ButtonSecondary>
    </>
  );
}
