// One Live stream for every tab of the origin. The browser ends this SharedWorker, and with it
// the stream, once its last tab is gone.
import { Hub, type HubMessage, type TabMessage } from "./live-hub";

const hub = new Hub();

// The DOM lib types `self` as a Window; a SharedWorker's own lib would clash with it.
(self as unknown as { onconnect: (event: MessageEvent) => void }).onconnect = (event) => {
  const port = event.ports[0];
  if (!port) return;
  let leave: (() => void) | undefined;
  port.onmessage = ({ data }: MessageEvent<TabMessage>) => {
    if (data === "stop") {
      leave?.();
      leave = undefined;
    } else if (leave) hub.follow(data.start);
    else leave = hub.join((message: HubMessage) => port.postMessage(message), data.start);
  };
};
