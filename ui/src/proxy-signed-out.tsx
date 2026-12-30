// The card over every page for a proxy whose own sign-in ended while a page was open.
import { useEffect, useState, type ReactNode } from "react";
import { PROXY_SIGNED_OUT } from "./api";
import { ButtonPrimary } from "./button";
import { Card } from "./pages/SignIn";
import { signedOutAt } from "./words";

/** The page stays under the card, so Reload still asks about what it holds unsaved. */
export function ProxySignedOut({ children }: { children: ReactNode }) {
  const [proxy, setProxy] = useState<string>();
  useEffect(() => {
    const show = (event: Event) => setProxy((event as CustomEvent<string>).detail);
    window.addEventListener(PROXY_SIGNED_OUT, show);
    return () => window.removeEventListener(PROXY_SIGNED_OUT, show);
  }, []);
  return (
    <>
      {proxy && (
        <Card title={signedOutAt(proxy)}>
          <div>
            <ButtonPrimary onClick={() => location.reload()}>Reload</ButtonPrimary>
          </div>
        </Card>
      )}
      <div hidden={!!proxy}>{children}</div>
    </>
  );
}
