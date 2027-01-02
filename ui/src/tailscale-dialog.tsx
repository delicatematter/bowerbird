// Settings > Advanced, on the HTTPS heading: how to get the two certificate files from Tailscale.
import { Fragment, useState, type ReactNode } from "react";
import { ButtonCopy, ButtonLink } from "./button";
import { useCopy } from "./common";
import { readToday } from "./free-text";
import { Modal } from "./modal";
import { PLACEHOLDER, tailscaleSetup } from "./tailscale-setup";
import type { SystemInfoOutput } from "./types";
import { SET_UP_WITH_TAILSCALE } from "./words";

const DNS_PAGE = "https://login.tailscale.com/admin/dns";
const GUIDE = "https://github.com/DelicateMatter/bowerbird/blob/main/docs/tailscale.md";

type Install = { info: Pick<SystemInfoOutput, "runs_as" | "container">; publicUrl: unknown };

export function TailscaleSetup(props: Install) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <ButtonLink onClick={() => setOpen(true)}>{SET_UP_WITH_TAILSCALE}</ButtonLink>
      {open && <SetupDialog {...props} onClose={() => setOpen(false)} />}
    </>
  );
}

function SetupDialog({ info, publicUrl, onClose }: Install & { onClose: () => void }) {
  const setup = tailscaleSetup({ runsAs: readToday(info.runs_as), container: info.container, publicUrl, port: window.location.port });
  return (
    <Modal label={SET_UP_WITH_TAILSCALE} className="guide-dialog" onClose={onClose}>
      <div className="dialog-head">
        <h2>{SET_UP_WITH_TAILSCALE}</h2>
      </div>
      <div className="dialog-scroll">
        <ol className="steps">
          <Step at={1}>
            On the{" "}
            <a href={DNS_PAGE} target="_blank" rel="noreferrer">
              DNS page
            </a>{" "}
            of Tailscale, turn on MagicDNS and HTTPS certificates.
          </Step>
          <Step at={2} commands={[setup.folder, setup.mount]}>
            {setup.mount ? "On the server, make a folder for the certificate, and mount it in Bowerbird's container." : "Make a folder for the certificate."}
          </Step>
          <Step at={3} commands={[setup.permit]}>
            Let Bowerbird's user get certificates from Tailscale.
          </Step>
          <Step at={4} commands={[setup.certificate]}>
            Get the certificate as that user.
            {setup.unnamed && (
              <>
                {" "}
                Here and in step 5, replace <code>{PLACEHOLDER}</code> with this server's name in Tailscale.
              </>
            )}
          </Step>
          <Step
            at={5}
            after={
              <dl>
                {setup.settings.map(([key, value]) => (
                  <Fragment key={key}>
                    <dt>
                      <code>{key}</code>
                    </dt>
                    <dd>
                      <code>{value}</code>
                    </dd>
                  </Fragment>
                ))}
              </dl>
            }
          >
            Fill in these settings from the top, then save.
          </Step>
        </ol>
        <p>Run step 4 every day from a timer. It renews the files before their 90 days end, and Bowerbird uses them within a minute, without a restart.</p>
      </div>
      <div className="actions">
        <button type="button" onClick={onClose}>
          Close
        </button>
        <a href={GUIDE} target="_blank" rel="noreferrer">
          Full guide
        </a>
      </div>
    </Modal>
  );
}

function Step({ at, commands = [], after, children }: { at: number; commands?: (string | undefined)[]; after?: ReactNode; children: ReactNode }) {
  return (
    <li>
      <span className="count">{at}</span>
      <span className="step-words">{children}</span>
      {commands.map((command) => command && <Command key={command} text={command} />)}
      {after}
    </li>
  );
}

/** A flag never breaks after its dashes. */
function Command({ text }: { text: string }) {
  const [copied, copy] = useCopy();
  return (
    <>
      <code>
        {text.split(/(--[a-z-]+)/).map((part, at) => (part.startsWith("--") ? <span key={at} className="flag">{part}</span> : part))}
      </code>
      <ButtonCopy one label={text} copied={copied} onClick={() => copy(() => text)} />
    </>
  );
}
