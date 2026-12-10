// Starts the iDeviceX web UI and sends interface errors to the log file.
import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { logEvent } from "./lib/api";

window.addEventListener("error", (e) => {
  logEvent("error", `Unhandled error: ${e.message} at ${e.filename}:${e.lineno}:${e.colno}\n${e.error?.stack ?? ""}`);
});
window.addEventListener("unhandledrejection", (e) => {
  const r = e.reason;
  logEvent("error", `Unhandled promise rejection: ${r instanceof Error ? `${r.message}\n${r.stack}` : String(r)}`);
});

const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
logEvent("info", `Interface ready: language ${navigator.language}, time zone ${tz}, pixel ratio ${window.devicePixelRatio}`);

mount(App, { target: document.getElementById("app")! });
