// Shared UI state: running operations with progress, dialogs, and the Undo item.

import { listen } from "@tauri-apps/api/event";
import { api, errText, type BackupEntry } from "./api";

export type Op = {
  id: string;
  label: string;
  done: number;
  total: number;
  bytes: boolean;
  message: string;
  state: "running" | "done" | "failed" | "cancelled";
  result: string;
  cancellable: boolean;
};

/** A checkbox field gives "1" when ticked and "" when not. */
type Field = { key: string; label: string; type?: "text" | "password" | "checkbox"; value?: string };
export type DialogSpec = {
  title: string;
  /** A first line in the text colour, above the body. */
  lead?: string;
  body?: string;
  /** Long text in an expandable area, such as release notes. */
  details?: { summary: string; text: string };
  /** Text shown in a box with a Copy button, such as a file path. */
  copy?: { label: string; text: string };
  /** Long fixed-width text in a scroll box, such as licence notices. */
  pre?: string;
  confirm?: string;
  cancel?: string | null;
  danger?: boolean;
  fields?: Field[];
};
type DialogState = DialogSpec & { resolve: (v: Record<string, string> | null) => void };

class Ui {
  ops = $state<Op[]>([]);
  dialog = $state<DialogState | null>(null);
  undo = $state<string | null>(null);
  /** The backup being browsed, shown in place of the current page. */
  browse = $state<BackupEntry | null>(null);
  /** The backup to compare with an older one, shown in place of the current page. */
  compare = $state<BackupEntry | null>(null);

  constructor() {
    listen<{ op_id: string; done: number; total: number; bytes: boolean; message: string }>("op-progress", (e) => {
      const op = this.ops.find((o) => o.id === e.payload.op_id);
      if (op && op.state === "running") {
        op.done = e.payload.done;
        op.total = e.payload.total;
        op.bytes = e.payload.bytes;
        op.message = e.payload.message;
      }
    });
  }

  /** Runs a long task with a progress card. Returns the result text, or null if it failed. */
  async run(label: string, task: (opId: string) => Promise<string | void>, cancellable = true): Promise<string | null> {
    const id = crypto.randomUUID();
    this.ops.push({ id, label, done: 0, total: 0, bytes: false, message: "Starting…", state: "running", result: "", cancellable });
    const op = this.ops.find((o) => o.id === id)!;
    try {
      const r = (await task(id)) ?? "Done.";
      op.state = "done";
      op.result = r;
      setTimeout(() => this.dismiss(id), 8000);
      return r;
    } catch (e) {
      const msg = errText(e);
      op.state = msg.startsWith("Cancelled") ? "cancelled" : "failed";
      op.result = msg;
      return null;
    } finally {
      this.refreshUndo();
    }
  }

  cancel(id: string) {
    api.cancelOp(id);
  }

  dismiss(id: string) {
    this.ops = this.ops.filter((o) => o.id !== id || o.state === "running");
  }

  async refreshUndo() {
    this.undo = await api.undoInfo().catch(() => null);
  }

  ask(spec: DialogSpec): Promise<Record<string, string> | null> {
    return new Promise((resolve) => {
      this.dialog = { ...spec, resolve };
    });
  }

  async confirm(spec: DialogSpec): Promise<boolean> {
    return (await this.ask(spec)) !== null;
  }

  /** Shows a message with one OK button. */
  async tell(title: string, body: string) {
    await this.ask({ title, body, confirm: "OK", cancel: null });
  }

  close(values: Record<string, string> | null) {
    const d = this.dialog;
    this.dialog = null;
    d?.resolve(values);
  }
}

export const ui = new Ui();
