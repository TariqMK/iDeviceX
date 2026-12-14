// Finds connected devices, pairs with them and reads device information.

use futures::StreamExt;
use idevice::{
    IdeviceError, IdeviceService,
    afc::AfcClient,
    diagnostics_relay::DiagnosticsRelayClient,
    lockdown::LockdownClient,
    provider::{IdeviceProvider, UsbmuxdProvider},
    usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection},
};
use plist::Value;
use serde::Serialize;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

pub const LABEL: &str = "iDeviceX";

/// Turns a library error into a sentence the user can act on.
pub fn friendly(e: IdeviceError) -> String {
    match e {
        IdeviceError::PasswordProtected => {
            "The device is locked. Unlock it, then try again.".into()
        }
        IdeviceError::UserDeniedPairing => "Trust was declined on the device.".into(),
        IdeviceError::PairingDialogResponsePending => {
            "Tap Trust on the device, then enter the passcode.".into()
        }
        IdeviceError::InvalidHostID => {
            "This device no longer trusts this computer. Pair it again from the device page.".into()
        }
        IdeviceError::DeviceNotFound => "The device is no longer connected.".into(),
        other => format!("Device error: {other}"),
    }
}

fn no_service() -> String {
    if cfg!(target_os = "windows") {
        "Apple Mobile Device Service is not running. Install the free \"Apple Devices\" app from the Microsoft Store (or iTunes), then open iDeviceX again.".into()
    } else if cfg!(target_os = "linux") {
        "usbmuxd is not running. Install the usbmuxd package (for example: sudo apt install usbmuxd), then connect the device again.".into()
    } else {
        "The macOS device service (usbmuxd) cannot be reached. Restart the Mac and try again."
            .into()
    }
}

pub async fn mux() -> Result<UsbmuxdConnection, String> {
    UsbmuxdConnection::default().await.map_err(|_| no_service())
}

/// A connection provider for one device. USB is preferred over Wi-Fi.
pub async fn provider(udid: &str) -> Result<UsbmuxdProvider, String> {
    let mut m = mux().await?;
    let devices = m.get_devices().await.map_err(friendly)?;
    let device = devices
        .iter()
        .filter(|d| d.udid == udid)
        .min_by_key(|d| !matches!(d.connection_type, Connection::Usb))
        .ok_or_else(|| "The device is no longer connected.".to_string())?;
    Ok(device.to_provider(UsbmuxdAddr::default(), LABEL))
}

/// Opens a lockdown session (needs pairing).
pub async fn session(p: &UsbmuxdProvider) -> Result<LockdownClient, String> {
    let mut ld = LockdownClient::connect(p).await.map_err(friendly)?;
    let pf = p.get_pairing_file().await.map_err(|_| {
        "This computer is not paired with the device yet. Select Pair on the device page."
            .to_string()
    })?;
    ld.start_session(&pf).await.map_err(friendly)?;
    Ok(ld)
}

// ---------- Plist helpers ----------

pub fn s(d: &plist::Dictionary, k: &str) -> Option<String> {
    d.get(k).and_then(|v| v.as_string()).map(str::to_string)
}

/// Every number in a dictionary as "Key=value" pairs, sorted by key. Used to log
/// the device's raw storage figures, which hold sizes only, no personal data.
pub fn disk_numbers(d: &plist::Dictionary) -> String {
    let mut pairs: Vec<String> = d
        .keys()
        .filter_map(|k| n(d, k).map(|v| format!("{k}={v}")))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        "none".into()
    } else {
        pairs.join(", ")
    }
}

/// Free space to show: the file system figure when there is one, otherwise the
/// lockdown figures (which include purgeable space, so they read high).
pub fn free_space(fs_free: Option<u64>, disk: &plist::Dictionary) -> Option<u64> {
    fs_free
        .or_else(|| n(disk, "AmountDataAvailable"))
        .or_else(|| n(disk, "TotalDataAvailable"))
}

pub fn n(d: &plist::Dictionary, k: &str) -> Option<u64> {
    match d.get(k)? {
        Value::Integer(i) => i
            .as_unsigned()
            .or_else(|| i.as_signed().map(|x| x.max(0) as u64)),
        Value::Real(r) => Some(*r as u64),
        _ => None,
    }
}
pub fn b(d: &plist::Dictionary, k: &str) -> Option<bool> {
    d.get(k).and_then(|v| v.as_boolean())
}
/// Finds the first value with this key anywhere inside nested dictionaries.
fn find<'a>(v: &'a Value, k: &str) -> Option<&'a Value> {
    match v {
        Value::Dictionary(d) => d.get(k).or_else(|| d.values().find_map(|x| find(x, k))),
        Value::Array(a) => a.iter().find_map(|x| find(x, k)),
        _ => None,
    }
}
fn find_n(v: &Value, k: &str) -> Option<u64> {
    match find(v, k)? {
        Value::Integer(i) => i.as_unsigned(),
        Value::Real(r) => Some(*r as u64),
        _ => None,
    }
}

// ---------- Device list ----------

#[derive(Serialize, Clone, Debug)]
pub struct DeviceSummary {
    pub udid: String,
    pub name: String,
    pub model: String,
    pub ios_version: String,
    pub connection: String,
    pub paired: bool,
}

pub async fn list_devices() -> Result<Vec<DeviceSummary>, String> {
    let mut m = mux().await?;
    let devices = m.get_devices().await.map_err(friendly)?;
    let mut out: Vec<DeviceSummary> = Vec::new();
    for d in &devices {
        if out.iter().any(|x| x.udid == d.udid) {
            continue;
        }
        let usb = devices
            .iter()
            .any(|x| x.udid == d.udid && matches!(x.connection_type, Connection::Usb));
        let paired = m.get_pair_record(&d.udid).await.is_ok();
        let p = d.to_provider(UsbmuxdAddr::default(), LABEL);
        // Name, model and version can be read before pairing.
        let (mut name, mut product, mut version) = (String::new(), String::new(), String::new());
        if let Ok(mut ld) = LockdownClient::connect(&p).await {
            if let Ok(Value::Dictionary(all)) = ld.get_value(None, None).await {
                name = s(&all, "DeviceName").unwrap_or_default();
                product = s(&all, "ProductType").unwrap_or_default();
                version = s(&all, "ProductVersion").unwrap_or_default();
            } else {
                for (key, slot) in [
                    ("DeviceName", &mut name),
                    ("ProductType", &mut product),
                    ("ProductVersion", &mut version),
                ] {
                    if let Ok(Value::String(v)) = ld.get_value(Some(key), None).await {
                        *slot = v;
                    }
                }
            }
        }
        out.push(DeviceSummary {
            udid: d.udid.clone(),
            name: if name.is_empty() {
                "Apple device".into()
            } else {
                name
            },
            model: model_label(&product),
            ios_version: version,
            connection: if usb { "USB".into() } else { "Wi-Fi".into() },
            paired,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Watches for devices being connected or removed and tells the UI.
/// Runs on its own thread because the event stream is not `Send`.
pub fn start_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            loop {
                if let Ok(mut m) = mux().await
                    && let Ok(mut events) = m.listen().await
                {
                    let _ = app.emit("devices-changed", ());
                    while let Some(ev) = events.next().await {
                        if ev.is_err() {
                            break;
                        }
                        let _ = app.emit("devices-changed", ());
                    }
                }
                let _ = app.emit("devices-changed", ());
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        });
    });
}

// ---------- Pairing ----------

pub async fn pair(udid: &str, cancel: CancellationToken) -> Result<(), String> {
    let p = provider(udid).await?;
    let mut m = mux().await?;
    let buid = m.get_buid().await.map_err(friendly)?;
    let host_id = uuid::Uuid::new_v4().to_string().to_uppercase();
    let mut ld = LockdownClient::connect(&p).await.map_err(friendly)?;
    // `pair` waits while the device shows the Trust dialog.
    let record = tokio::select! {
        r = ld.pair(host_id, buid, Some(LABEL)) => r.map_err(friendly)?,
        _ = cancel.cancelled() => return Err(crate::ops::CANCELLED.into()),
        _ = tokio::time::sleep(Duration::from_secs(180)) => {
            return Err("No answer from the device. Unlock it, tap Trust, then try again.".into())
        }
    };
    let bytes = record.serialize().map_err(friendly)?;
    let mut m = mux().await?;
    m.save_pair_record(udid, bytes).await.map_err(|e| {
        format!("The device trusts this computer, but the pairing record could not be saved: {e}")
    })
}

/// Saves this computer's pairing record for the device as a plist file. It holds the keys that
/// let a computer talk to the device, so the file is made readable by its owner only.
pub async fn export_pair_record(udid: &str, path: &std::path::Path) -> Result<(), String> {
    let mut m = mux().await?;
    let record = m.get_pair_record(udid).await.map_err(|_| {
        "This computer is not paired with the device yet. Select Pair on the device page."
            .to_string()
    })?;
    let bytes = record.serialize().map_err(friendly)?;
    let tmp = path.with_extension("idevicex-part");
    let write = || -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        std::io::Write::write_all(&mut opts.open(&tmp)?, &bytes)?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not save {}: {e}", path.display())
    })
}

pub async fn unpair(udid: &str) -> Result<(), String> {
    let p = provider(udid).await?;
    if let Ok(pf) = p.get_pairing_file().await {
        let mut ld = LockdownClient::connect(&p).await.map_err(friendly)?;
        let _ = ld.unpair(pf.host_id.clone()).await;
    }
    let mut m = mux().await?;
    m.delete_pair_record(udid).await.map_err(friendly)
}

// ---------- Overview ----------

#[derive(Serialize, Default, Debug)]
pub struct Battery {
    pub level: Option<u64>,
    pub charging: Option<bool>,
    pub health_percent: Option<u64>,
    pub cycle_count: Option<u64>,
    pub design_capacity: Option<u64>,
    pub full_capacity: Option<u64>,
}

#[derive(Serialize, Default, Debug)]
pub struct Overview {
    pub udid: String,
    pub name: String,
    pub model: String,
    pub product_type: String,
    pub ios_version: String,
    pub build: String,
    pub serial: String,
    pub model_number: String,
    pub phone_number: String,
    pub imei: String,
    pub wifi_address: String,
    pub bluetooth_address: String,
    pub storage_total: Option<u64>,
    pub storage_free: Option<u64>,
    pub battery: Battery,
    pub backup_encrypted: Option<bool>,
    /// Parts the device did not give in time or refused, for example "storage". The
    /// device is usually locked or busy when this is not empty.
    pub missing: Vec<String>,
}

/// Time limit for connecting and reading the device details. The page has nothing to
/// show without them, so this step fails when the device does not answer.
pub const DETAILS_LIMIT: Duration = Duration::from_secs(45);
/// Time limit for each optional step (storage, free space, battery health). A slow step
/// is left out so the rest of the page still shows.
pub const PART_LIMIT: Duration = Duration::from_secs(15);

/// Runs one step of the Overview with a time limit, and logs how long it took.
/// The error is the device's error, or a note that the time ran out.
pub async fn timed<T, E: std::fmt::Display>(
    name: &str,
    limit: Duration,
    fut: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, String> {
    let start = std::time::Instant::now();
    log::info!("Overview: {name} started");
    let r = match tokio::time::timeout(limit, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err(format!("no answer within {} s", limit.as_secs())),
    };
    let ms = start.elapsed().as_millis();
    match &r {
        Ok(_) => log::info!("Overview: {name} finished in {ms} ms"),
        Err(e) => log::warn!("Overview: {name} failed after {ms} ms: {e}"),
    }
    r
}

/// Reads the Overview page. `step` is called with a line saying what is being read now.
pub async fn overview(udid: &str, step: impl Fn(&str)) -> Result<Overview, String> {
    step("Connecting to the device…");
    let connect = async {
        let p = provider(udid).await?;
        let ld = session(&p).await?;
        Ok::<_, String>((p, ld))
    };
    let (p, mut ld) = timed("connect", DETAILS_LIMIT, connect)
        .await
        .map_err(slow)?;

    step("Reading the device details…");
    let details = async { ld.get_value(None, None).await.map_err(friendly) };
    let all = match timed("device details", DETAILS_LIMIT, details)
        .await
        .map_err(slow)?
    {
        Value::Dictionary(d) => d,
        _ => plist::Dictionary::new(),
    };

    // Storage, charge and backup settings come from the same lockdown session. If it runs out
    // of time part way, a late answer could be read as the next one, so all three are left out.
    step("Reading storage and battery charge…");
    let domains = async {
        let disk = ld.get_value(None, Some("com.apple.disk_usage")).await;
        let batt = ld.get_value(None, Some("com.apple.mobile.battery")).await;
        let backup = ld.get_value(None, Some("com.apple.mobile.backup")).await;
        Ok::<_, std::convert::Infallible>((disk, batt, backup))
    };
    let mut missing = Vec::new();
    let mut dict = |part: &str, v: Result<Value, IdeviceError>| match v {
        Ok(Value::Dictionary(d)) => d,
        Ok(_) => plist::Dictionary::new(),
        Err(e) => {
            log::warn!("Overview: the device refused {part}: {e}");
            if part != "backup settings" {
                missing.push(part.to_string());
            }
            plist::Dictionary::new()
        }
    };
    let (disk, batt, backup) = match timed("storage and charge", PART_LIMIT, domains).await {
        Ok((d, b, k)) => (
            dict("storage", d),
            dict("battery charge", b),
            dict("backup settings", k),
        ),
        Err(_) => {
            missing.push("storage".to_string());
            missing.push("battery charge".to_string());
            Default::default()
        }
    };
    log::info!("Disk usage from device: {}", disk_numbers(&disk));

    let product = s(&all, "ProductType").unwrap_or_default();
    let mut o = Overview {
        udid: udid.to_string(),
        name: s(&all, "DeviceName").unwrap_or_default(),
        model: model_name(&product),
        product_type: product,
        ios_version: s(&all, "ProductVersion").unwrap_or_default(),
        build: s(&all, "BuildVersion").unwrap_or_default(),
        serial: s(&all, "SerialNumber").unwrap_or_default(),
        model_number: format!(
            "{}{}",
            s(&all, "ModelNumber").unwrap_or_default(),
            s(&all, "RegionInfo").unwrap_or_default()
        ),
        phone_number: s(&all, "PhoneNumber").unwrap_or_default(),
        imei: s(&all, "InternationalMobileEquipmentIdentity").unwrap_or_default(),
        wifi_address: s(&all, "WiFiAddress").unwrap_or_default(),
        bluetooth_address: s(&all, "BluetoothAddress").unwrap_or_default(),
        storage_total: n(&disk, "TotalDiskCapacity"),
        storage_free: None,
        battery: Battery {
            level: n(&batt, "BatteryCurrentCapacity"),
            charging: b(&batt, "BatteryIsCharging"),
            ..Default::default()
        },
        backup_encrypted: b(&backup, "WillEncrypt"),
        missing,
    };

    // Free space comes from the file system (AFC). The lockdown figures count
    // purgeable space (iCloud-optimised photos, caches) as free, so they can be
    // tens of GB higher than the free space shown on the device.
    step("Reading free space…");
    let afc = async {
        let mut afc = AfcClient::connect(&p).await?;
        afc.get_device_info().await
    };
    let fs_free = timed("free space", PART_LIMIT, afc)
        .await
        .ok()
        .map(|i| i.free_bytes as u64);
    log::info!("Free space from the file system: {fs_free:?}");
    o.storage_free = free_space(fs_free, &disk);
    if o.storage_free.is_none() && !o.missing.iter().any(|m| m == "storage") {
        o.missing.push("free space".to_string());
    }

    // Battery health comes from the power source in the I/O Registry.
    step("Reading battery health…");
    let health = async {
        let mut diag = DiagnosticsRelayClient::connect(&p).await?;
        let reg = diag.ioregistry(None, None, Some("IOPMPowerSource")).await;
        let _ = diag.goodbye().await;
        reg
    };
    match timed("battery health", PART_LIMIT, health).await {
        Ok(Some(reg)) => {
            let v = Value::Dictionary(reg);
            let design = find_n(&v, "DesignCapacity");
            let full =
                find_n(&v, "NominalChargeCapacity").or_else(|| find_n(&v, "AppleRawMaxCapacity"));
            o.battery.cycle_count = find_n(&v, "CycleCount");
            o.battery.design_capacity = design;
            o.battery.full_capacity = full;
            o.battery.health_percent = find_n(&v, "MaximumCapacityPercent").or(match (full, design)
            {
                (Some(f), Some(d)) if d > 0 => Some(((f * 100) / d).min(100)),
                _ => None,
            });
        }
        Ok(None) => {}
        Err(_) => o.missing.push("battery health".to_string()),
    }
    Ok(o)
}

/// The error for a required Overview step: a plain sentence when the device ran out of time,
/// otherwise the device's own error.
pub fn slow(e: String) -> String {
    if e.starts_with("no answer within") {
        format!(
            "The device did not answer within {} seconds. Unlock it and keep it connected, then select Try again.",
            DETAILS_LIMIT.as_secs()
        )
    } else {
        e
    }
}

pub async fn rename(udid: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name.".into());
    }
    let p = provider(udid).await?;
    let mut ld = session(&p).await?;
    ld.set_value("DeviceName", Value::String(name.to_string()), None)
        .await
        .map_err(friendly)
}

/// The lockdown domain that holds the Wi-Fi sync setting.
const WIRELESS: &str = "com.apple.mobile.wireless_lockdown";

/// Whether the device can be reached over Wi-Fi by computers it trusts ("Wi-Fi sync").
pub async fn wifi_sync(udid: &str) -> Result<bool, String> {
    let p = provider(udid).await?;
    let mut ld = session(&p).await?;
    let v = ld.get_value(None, Some(WIRELESS)).await.map_err(friendly)?;
    Ok(v.as_dictionary().and_then(|d| b(d, "EnableWifiConnections")).unwrap_or(false))
}

/// Turns Wi-Fi sync on or off. The device must be connected by cable to change it.
pub async fn set_wifi_sync(udid: &str, on: bool) -> Result<(), String> {
    let p = provider(udid).await?;
    let mut ld = session(&p).await?;
    ld.set_value("EnableWifiConnections", Value::Boolean(on), Some(WIRELESS))
        .await
        .map_err(friendly)?;
    log::info!("Wi-Fi sync turned {}", if on { "on" } else { "off" });
    Ok(())
}

pub async fn power(udid: &str, action: &str) -> Result<(), String> {
    let p = provider(udid).await?;
    let mut diag = DiagnosticsRelayClient::connect(&p)
        .await
        .map_err(friendly)?;
    match action {
        "restart" => diag.restart().await,
        "shutdown" => diag.shutdown().await,
        _ => return Err("Unknown action.".into()),
    }
    .map_err(friendly)
}

/// The I/O Registry as an XML plist, for the Export I/O Registry tool.
pub async fn ioregistry_xml(udid: &str) -> Result<Vec<u8>, String> {
    let p = provider(udid).await?;
    let mut diag = DiagnosticsRelayClient::connect(&p)
        .await
        .map_err(friendly)?;
    let reg = diag
        .ioregistry(Some("IODeviceTree"), None, None)
        .await
        .map_err(friendly)?
        .unwrap_or_default();
    let mut out = Vec::new();
    plist::to_writer_xml(&mut out, &Value::Dictionary(reg)).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Marketing name for a product type such as "iPhone15,2". Unknown types are shown as they are.
pub fn model_name(product: &str) -> String {
    let name = match product {
        "iPhone6,1" | "iPhone6,2" => "iPhone 5s",
        "iPhone7,2" => "iPhone 6",
        "iPhone7,1" => "iPhone 6 Plus",
        "iPhone8,1" => "iPhone 6s",
        "iPhone8,2" => "iPhone 6s Plus",
        "iPhone8,4" => "iPhone SE (1st generation)",
        "iPhone9,1" | "iPhone9,3" => "iPhone 7",
        "iPhone9,2" | "iPhone9,4" => "iPhone 7 Plus",
        "iPhone10,1" | "iPhone10,4" => "iPhone 8",
        "iPhone10,2" | "iPhone10,5" => "iPhone 8 Plus",
        "iPhone10,3" | "iPhone10,6" => "iPhone X",
        "iPhone11,2" => "iPhone XS",
        "iPhone11,4" | "iPhone11,6" => "iPhone XS Max",
        "iPhone11,8" => "iPhone XR",
        "iPhone12,1" => "iPhone 11",
        "iPhone12,3" => "iPhone 11 Pro",
        "iPhone12,5" => "iPhone 11 Pro Max",
        "iPhone12,8" => "iPhone SE (2nd generation)",
        "iPhone13,1" => "iPhone 12 mini",
        "iPhone13,2" => "iPhone 12",
        "iPhone13,3" => "iPhone 12 Pro",
        "iPhone13,4" => "iPhone 12 Pro Max",
        "iPhone14,4" => "iPhone 13 mini",
        "iPhone14,5" => "iPhone 13",
        "iPhone14,2" => "iPhone 13 Pro",
        "iPhone14,3" => "iPhone 13 Pro Max",
        "iPhone14,6" => "iPhone SE (3rd generation)",
        "iPhone14,7" => "iPhone 14",
        "iPhone14,8" => "iPhone 14 Plus",
        "iPhone15,2" => "iPhone 14 Pro",
        "iPhone15,3" => "iPhone 14 Pro Max",
        "iPhone15,4" => "iPhone 15",
        "iPhone15,5" => "iPhone 15 Plus",
        "iPhone16,1" => "iPhone 15 Pro",
        "iPhone16,2" => "iPhone 15 Pro Max",
        "iPhone17,3" => "iPhone 16",
        "iPhone17,4" => "iPhone 16 Plus",
        "iPhone17,1" => "iPhone 16 Pro",
        "iPhone17,2" => "iPhone 16 Pro Max",
        "iPhone17,5" => "iPhone 16e",
        "iPhone18,3" => "iPhone 17",
        "iPhone18,4" => "iPhone Air",
        "iPhone18,1" => "iPhone 17 Pro",
        "iPhone18,2" => "iPhone 17 Pro Max",
        "iPhone18,5" => "iPhone 17e",
        // From EveryMac's list of model identifiers and Xcode's device list; Apple publishes only the
        // model numbers (A3447 and others). iPhone19,3 is the US 18 Pro Max, iPhone19,7 the others.
        "iPhone19,2" => "iPhone 18 Pro",
        "iPhone19,3" | "iPhone19,7" => "iPhone 18 Pro Max",
        "iPhone19,4" => "iPhone Duo",
        "iPad7,11" | "iPad7,12" => "iPad (7th generation)",
        "iPad11,6" | "iPad11,7" => "iPad (8th generation)",
        "iPad12,1" | "iPad12,2" => "iPad (9th generation)",
        "iPad13,18" | "iPad13,19" => "iPad (10th generation)",
        "iPad15,7" | "iPad15,8" => "iPad (A16)",
        "iPad11,1" | "iPad11,2" => "iPad mini (5th generation)",
        "iPad14,1" | "iPad14,2" => "iPad mini (6th generation)",
        "iPad16,1" | "iPad16,2" => "iPad mini (A17 Pro)",
        "iPad19,1" | "iPad19,2" => "iPad mini (A20 Pro)",
        "iPad11,3" | "iPad11,4" => "iPad Air (3rd generation)",
        "iPad13,1" | "iPad13,2" => "iPad Air (4th generation)",
        "iPad13,16" | "iPad13,17" => "iPad Air (5th generation)",
        "iPad14,8" | "iPad14,9" => "iPad Air 11-inch (M2)",
        "iPad14,10" | "iPad14,11" => "iPad Air 13-inch (M2)",
        "iPad15,3" | "iPad15,4" => "iPad Air 11-inch (M3)",
        "iPad15,5" | "iPad15,6" => "iPad Air 13-inch (M3)",
        "iPad16,8" | "iPad16,9" => "iPad Air 11-inch (M4)",
        "iPad16,10" | "iPad16,11" => "iPad Air 13-inch (M4)",
        "iPad8,1" | "iPad8,2" | "iPad8,3" | "iPad8,4" => "iPad Pro 11-inch (1st generation)",
        "iPad8,5" | "iPad8,6" | "iPad8,7" | "iPad8,8" => "iPad Pro 12.9-inch (3rd generation)",
        "iPad8,9" | "iPad8,10" => "iPad Pro 11-inch (2nd generation)",
        "iPad8,11" | "iPad8,12" => "iPad Pro 12.9-inch (4th generation)",
        "iPad13,4" | "iPad13,5" | "iPad13,6" | "iPad13,7" => "iPad Pro 11-inch (3rd generation)",
        "iPad13,8" | "iPad13,9" | "iPad13,10" | "iPad13,11" => "iPad Pro 12.9-inch (5th generation)",
        "iPad14,3" | "iPad14,4" => "iPad Pro 11-inch (4th generation)",
        "iPad14,5" | "iPad14,6" => "iPad Pro 12.9-inch (6th generation)",
        "iPad16,3" | "iPad16,4" => "iPad Pro 11-inch (M4)",
        "iPad16,5" | "iPad16,6" => "iPad Pro 13-inch (M4)",
        "iPad17,1" | "iPad17,2" => "iPad Pro 11-inch (M5)",
        "iPad17,3" | "iPad17,4" => "iPad Pro 13-inch (M5)",
        _ => "",
    };
    if !name.is_empty() {
        name.to_string()
    } else if product.is_empty() {
        "Unknown model".into()
    } else {
        product.to_string()
    }
}

/// The model name with its model code, such as "iPad Pro 11-inch (3rd generation) (iPad13,4)".
/// Unknown codes are shown as they are.
pub fn model_label(product: &str) -> String {
    let name = model_name(product);
    if product.is_empty() || name == product {
        name
    } else {
        format!("{name} ({product})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn timed_gives_up_on_a_device_that_does_not_answer() {
        let start = std::time::Instant::now();
        let never = std::future::pending::<Result<(), String>>();
        let r = timed("test", Duration::from_millis(50), never).await;
        assert_eq!(r, Err("no answer within 0 s".to_string()));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn timed_passes_answers_and_errors_through() {
        let ok = timed("test", PART_LIMIT, async { Ok::<_, String>(7) }).await;
        assert_eq!(ok, Ok(7));
        let err = timed("test", PART_LIMIT, async { Err::<(), _>("locked") }).await;
        assert_eq!(err, Err("locked".to_string()));
    }

    #[test]
    fn slow_explains_a_timeout_and_keeps_other_errors() {
        assert!(slow("no answer within 45 s".into()).contains("Unlock it"));
        assert_eq!(slow("The device is locked.".into()), "The device is locked.");
    }

    #[test]
    fn disk_numbers_lists_only_numbers_sorted() {
        let mut d = plist::Dictionary::new();
        d.insert("TotalDataAvailable".into(), Value::Integer(500.into()));
        d.insert("AmountDataAvailable".into(), Value::Integer(300.into()));
        d.insert("Note".into(), Value::String("ignored".into()));
        assert_eq!(
            disk_numbers(&d),
            "AmountDataAvailable=300, TotalDataAvailable=500"
        );
        assert_eq!(disk_numbers(&plist::Dictionary::new()), "none");
    }

    #[test]
    fn free_space_prefers_the_file_system() {
        let mut d = plist::Dictionary::new();
        d.insert(
            "TotalDataAvailable".into(),
            Value::Integer(71_000_000_000u64.into()),
        );
        d.insert(
            "AmountDataAvailable".into(),
            Value::Integer(70_000_000_000u64.into()),
        );
        assert_eq!(free_space(Some(9_000_000_000), &d), Some(9_000_000_000));
        assert_eq!(free_space(None, &d), Some(70_000_000_000));
        assert_eq!(free_space(None, &plist::Dictionary::new()), None);
    }

    #[test]
    fn model_names() {
        assert_eq!(model_name("iPhone15,2"), "iPhone 14 Pro");
        assert_eq!(model_name("iPad99,9"), "iPad99,9");
        assert_eq!(model_name(""), "Unknown model");
        assert_eq!(model_name("iPad13,4"), "iPad Pro 11-inch (3rd generation)");
        assert_eq!(model_name("iPhone9,3"), "iPhone 7");
        assert_eq!(model_name("iPhone18,2"), "iPhone 17 Pro Max");
        assert_eq!(model_label("iPhone19,4"), "iPhone Duo (iPhone19,4)");
        assert_eq!(model_name("iPhone18,5"), "iPhone 17e");
        assert_eq!(model_name("iPhone19,7"), "iPhone 18 Pro Max");
        assert_eq!(model_name("iPad17,4"), "iPad Pro 13-inch (M5)");
        assert_eq!(model_name("iPad16,10"), "iPad Air 13-inch (M4)");
        assert_eq!(model_name("iPad19,2"), "iPad mini (A20 Pro)");
        assert_eq!(model_label("iPhone16,1"), "iPhone 15 Pro (iPhone16,1)");
        assert_eq!(model_label("iPad13,4"), "iPad Pro 11-inch (3rd generation) (iPad13,4)");
        assert_eq!(model_label("iPad99,9"), "iPad99,9");
        assert_eq!(model_label(""), "Unknown model");
    }

    #[test]
    fn find_nested_values() {
        let v = plist::Value::Dictionary(
            [(
                "Root".to_string(),
                plist::Value::Dictionary(
                    [("CycleCount".to_string(), plist::Value::Integer(42.into()))]
                        .into_iter()
                        .collect(),
                ),
            )]
            .into_iter()
            .collect(),
        );
        assert_eq!(find_n(&v, "CycleCount"), Some(42));
        assert_eq!(find_n(&v, "Missing"), None);
    }
}
