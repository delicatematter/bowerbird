import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { paintLast } from "../theme";
import { answerCalls } from "./answers";
import { Components } from "./Components";
import "../style.css";
import "../drawings.css";
import "./library.css";

paintLast();
answerCalls();

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <main id="main">
        <Components />
      </main>
    </StrictMode>,
  );
}
