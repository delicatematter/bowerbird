import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { paintLast } from "./palette";
import { App } from "./App";
import "./style.css";
import "./drawings.css";

paintLast();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
