// Device tools: live console log and crash report export.

use crate::device::{friendly, provider};
use crate::files::{self, Copy};
use crate::ops::Reporter;
use idevice::{
    IdeviceService,
    crashreportcopymobile::{CrashReportCopyMobileClient, flush_reports},
    syslog_relay::SyslogRelayClient,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

/// Streams the device console to the UI in batches until `cancel` fires.
pub async fn stream_syslog(
    app: AppHandle,
    udid: String,
    cancel: CancellationToken,
) -> Result<(), String> {
    let p = provider(&udid).await?;
    let mut client = SyslogRelayClient::connect(&p).await.map_err(friendly)?;
    let mut batch: Vec<String> = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(250));
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = tick.tick() => {
                if !batch.is_empty() {
                    let _ = app.emit("syslog", (&udid, std::mem::take(&mut batch)));
                }
            }
            line = client.next() => match line {
                Ok(l) => batch.push(l),
                Err(e) => {
                    let _ = app.emit("syslog", (&udid, std::mem::take(&mut batch)));
                    return Err(friendly(e));
                }
            }
        }
    }
    Ok(())
}

/// Copies every crash report into a new folder inside `dest`. Reports stay on the device.
pub async fn export_crash_reports(
    udid: &str,
    dest: &Path,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<(PathBuf, u64), String> {
    let p = provider(udid).await?;
    rep.force(0, 0, false, "Collecting crash reports…");
    // Moves new reports into the folder this service can read. Failing here is not fatal.
    let _ = flush_reports(&p).await;
    let client = CrashReportCopyMobileClient::connect(&p)
        .await
        .map_err(friendly)?;
    let mut ac = client.to_afc_client();
    let names: Vec<String> = files::list(&mut ac, "/")
        .await?
        .into_iter()
        .map(|e| e.path)
        .collect();
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
    let folder = files::unique_local(dest, &format!("Crash Reports {stamp}"));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut c = Copy {
        rep,
        cancel,
        done: 0,
        total: 0,
        files: 0,
    };
    files::download(&mut ac, &names, &folder, &mut c).await?;
    Ok((folder, c.files))
}
