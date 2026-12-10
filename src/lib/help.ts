// Help actions shared by Settings and the macOS Help menu: View Logs, Report a Problem and Licences.

import { api, errText, fileManager, type AppInfo } from "./api";
import { ui } from "./ui.svelte";

/** The first line the licence generator writes, so a missing file (served as the app page) is spotted. */
const LICENCES_HEADER = "iDeviceX third-party licences";

export const help = {
  async viewLogs(info: AppInfo | null) {
    try {
      await api.viewLogs();
    } catch (e) {
      const path = info?.log_path ?? "";
      ui.ask({
        title: "View Logs",
        body: `iDeviceX couldn't show the log file in the ${fileManager}. ${errText(e)} You can find it here:`,
        copy: path ? { label: "Copy Path", text: path } : undefined,
        confirm: "Close",
        cancel: null,
      });
    }
  },

  async reportProblem() {
    try {
      await api.reportProblem();
    } catch (e) {
      ui.tell("Report a Problem", `iDeviceX couldn't open your browser. ${errText(e)}`);
    }
  },

  async licences() {
    let text = "";
    try {
      const r = await fetch("/THIRD-PARTY-LICENSES.txt");
      if (r.ok) text = await r.text();
    } catch {
      text = "";
    }
    if (!text.startsWith(LICENCES_HEADER)) {
      ui.tell("Licences", "The licence notices of the libraries iDeviceX uses are added to release builds. This build was made without them.");
      return;
    }
    ui.ask({
      title: "Licences",
      body: "iDeviceX is built with these open-source libraries. Their licence notices follow.",
      pre: text,
      confirm: "Close",
      cancel: null,
    });
  },
};
