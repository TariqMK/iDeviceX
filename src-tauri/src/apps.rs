// Lists, installs and removes apps on the device, and reads their icons.

use crate::device::{b, friendly, n, provider, s};
use crate::files::{self, Copy};
use crate::ops::{CANCELLED, Reporter};
use base64::Engine;
use idevice::{
    IdeviceService, afc::AfcClient, installation_proxy::InstallationProxyClient,
    springboardservices::SpringBoardServicesClient,
};
use serde::Serialize;
use std::path::Path;
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Clone, Debug)]
pub struct App {
    pub bundle_id: String,
    pub name: String,
    pub version: String,
    pub app_size: Option<u64>,
    pub data_size: Option<u64>,
    pub file_sharing: bool,
}

pub async fn list(udid: &str) -> Result<Vec<App>, String> {
    let p = provider(udid).await?;
    let mut ip = InstallationProxyClient::connect(&p)
        .await
        .map_err(friendly)?;
    let apps = ip.get_apps(Some("User"), None).await.map_err(friendly)?;
    let mut out: Vec<App> = apps
        .into_iter()
        .filter_map(|(id, v)| {
            let d = v.into_dictionary()?;
            Some(App {
                name: s(&d, "CFBundleDisplayName")
                    .or_else(|| s(&d, "CFBundleName"))
                    .unwrap_or_else(|| id.clone()),
                version: s(&d, "CFBundleShortVersionString").unwrap_or_default(),
                app_size: n(&d, "StaticDiskUsage"),
                data_size: n(&d, "DynamicDiskUsage"),
                file_sharing: b(&d, "UIFileSharingEnabled").unwrap_or(false),
                bundle_id: id,
            })
        })
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(out)
}

/// App icons as PNG data URLs, read over one connection.
pub async fn icons(udid: &str, ids: &[String]) -> Result<Vec<(String, Option<String>)>, String> {
    let p = provider(udid).await?;
    let mut sb = SpringBoardServicesClient::connect(&p)
        .await
        .map_err(friendly)?;
    let mut out = Vec::new();
    for id in ids {
        let icon = sb
            .get_icon_pngdata(id.clone())
            .await
            .ok()
            .filter(|d| !d.is_empty())
            .map(|d| {
                format!(
                    "data:image/png;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(d)
                )
            });
        out.push((id.clone(), icon));
    }
    Ok(out)
}

/// Copies an .ipa to the device's staging folder, installs it, then removes the copy.
pub async fn install(
    udid: &str,
    ipa: &Path,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let p = provider(udid).await?;
    let mut ac = AfcClient::connect(&p).await.map_err(friendly)?;
    let _ = ac.mk_dir("/PublicStaging").await;
    let staged = {
        let mut c = Copy {
            rep,
            cancel,
            done: 0,
            total: 0,
            files: 0,
        };
        files::upload(&mut ac, &[ipa.to_path_buf()], "/PublicStaging", &mut c).await?
    };
    let staged = staged[0].clone();
    if cancel.is_cancelled() {
        let _ = ac.remove(staged).await;
        return Err(CANCELLED.into());
    }
    rep.force(0, 100, false, "Installing…");
    let mut ip = InstallationProxyClient::connect(&p)
        .await
        .map_err(friendly)?;
    let result = ip
        .install_with_callback(
            staged.trim_start_matches('/').to_string(),
            None,
            |(pct, r): (u64, &Reporter)| {
                r.report(pct, 100, false, "Installing…");
                async {}
            },
            rep,
        )
        .await
        .map_err(|e| format!("The app could not be installed: {e}"));
    let _ = ac.remove(staged).await;
    result
}

pub async fn uninstall(udid: &str, bundle_id: &str) -> Result<(), String> {
    let p = provider(udid).await?;
    let mut ip = InstallationProxyClient::connect(&p)
        .await
        .map_err(friendly)?;
    ip.uninstall(bundle_id.to_string(), None)
        .await
        .map_err(|e| format!("The app could not be removed: {e}"))
}
