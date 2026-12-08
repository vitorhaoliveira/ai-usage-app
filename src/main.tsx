import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./styles.css";

const os = ["Windows", "Linux"].find((name) => navigator.userAgent.includes(name));
if (os) document.documentElement.dataset.os = os.toLowerCase();

const root = document.getElementById("root");
if (!root) throw new Error("#root is missing");
createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
