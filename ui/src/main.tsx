import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { paintLast } from "./theme";
import { App } from "./App";
import { ProxySignedOut } from "./proxy-signed-out";
import { Unauthorized } from "./unauthorized";
import "./style.css";
import "./drawings.css";

paintLast();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <ProxySignedOut>
        <App />
        <Unauthorized />
      </ProxySignedOut>
    </StrictMode>,
  );
}
