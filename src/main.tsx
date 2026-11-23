import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { OverlayView } from "./views/OverlayView";
import "./index.css";

const view = new URLSearchParams(window.location.search).get("view");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    {view === "overlay" ? <OverlayView /> : <App compact={view === "result"} />}
  </React.StrictMode>,
);
