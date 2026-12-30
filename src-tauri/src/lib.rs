mod cctv;
mod network;
mod oui;
mod ping;
mod scanner;
mod updater;
mod wifi;

use cctv::{CctvDevice, PortScanReport};
use network::{ApplyNetworkRequest, ApplyNetworkResponse, NetworkAdapter, PublicIpInfo};
use ping::PingState;
use scanner::{ScanStarted, ScanState};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use updater::UpdateInfo;
use wifi::WifiNetwork;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpProfile {
    id: String,
    name: String,
    ip_address: String,
    subnet_mask: String,
    gateway: String,
    dns_primary: String,
    dns_secondary: String,
}

#[tauri::command]
async fn list_network_adapters() -> Result<Vec<NetworkAdapter>, String> {
    tokio::task::spawn_blocking(network::list_adapters)
        .await
        .map_err(|e| format!("Error interno al consultar adaptadores: {e}"))?
}

#[tauri::command]
async fn apply_network_config(
    request: ApplyNetworkRequest,
) -> Result<ApplyNetworkResponse, String> {
    tokio::task::spawn_blocking(move || network::apply_config(&request))
        .await
        .map_err(|e| format!("Error interno al aplicar configuración: {e}"))?
}

#[tauri::command]
async fn get_public_ip() -> PublicIpInfo {
    network::fetch_public_ip().await
}

#[tauri::command]
fn get_platform_info() -> String {
    #[cfg(target_os = "windows")]
    {
        "Windows".to_string()
    }
    #[cfg(target_os = "linux")]
    {
        "Linux".to_string()
    }
    #[cfg(target_os = "macos")]
    {
        "macOS".to_string()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        std::env::consts::OS.to_string()
    }
}

#[tauri::command]
fn start_ip_scan(
    app: AppHandle,
    state: State<'_, ScanState>,
    range: String,
) -> Result<ScanStarted, String> {
    scanner::start_scan(app, &state, &range)
}

#[tauri::command]
fn stop_ip_scan(state: State<'_, ScanState>) -> Result<(), String> {
    scanner::stop_scan(&state);
    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    scanner::open_external_url(&url)
}

#[tauri::command]
async fn save_csv_file(filename: String, content: String) -> Result<Option<String>, String> {
    let trimmed = filename.trim();
    let base = if trimmed.is_empty() {
        "export.csv".to_string()
    } else if trimmed.to_ascii_lowercase().ends_with(".csv") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.csv")
    };

    let handle = rfd::AsyncFileDialog::new()
        .set_title("Guardar archivo CSV")
        .add_filter("Archivo CSV (*.csv)", &["csv"])
        .set_file_name(&base)
        .save_file()
        .await;

    let Some(file) = handle else {
        return Ok(None);
    };

    let mut path = file.path().to_path_buf();
    if path.extension().is_none() {
        path.set_extension("csv");
    }

    let payload = if content.starts_with('\u{FEFF}') {
        content
    } else {
        format!("\u{FEFF}{content}")
    };

    let write_path = path.clone();
    tokio::task::spawn_blocking(move || std::fs::write(&write_path, payload.as_bytes()))
        .await
        .map_err(|e| format!("Error interno al guardar CSV: {e}"))?
        .map_err(|e| format!("No se pudo escribir el archivo CSV: {e}"))?;

    Ok(Some(path.to_string_lossy().to_string()))
}

#[tauri::command]
async fn scan_wifi_networks() -> Result<Vec<WifiNetwork>, String> {
    tokio::task::spawn_blocking(wifi::scan_networks)
        .await
        .map_err(|e| format!("Error interno al escanear Wi-Fi: {e}"))?
}

#[tauri::command]
fn start_ping(
    app: AppHandle,
    state: State<'_, PingState>,
    target: String,
    count: Option<u32>,
    interval_ms: u64,
) -> Result<(), String> {
    ping::start_ping(app, &state, &target, count, interval_ms)
}

#[tauri::command]
fn stop_ping(state: State<'_, PingState>) -> Result<(), String> {
    ping::stop_ping(&state);
    Ok(())
}

#[tauri::command]
fn load_ip_profiles(app: AppHandle) -> Result<Vec<IpProfile>, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("No se pudo obtener el directorio de configuración: {e}"))?;
    let path = dir.join("ip_profiles.json");
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("No se pudieron leer los perfiles guardados: {e}"))?;
    let profiles: Vec<IpProfile> = serde_json::from_str(&raw).unwrap_or_default();
    Ok(profiles)
}

#[tauri::command]
fn save_ip_profiles(app: AppHandle, profiles: Vec<IpProfile>) -> Result<(), String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| format!("No se pudo obtener el directorio de configuración: {e}"))?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("No se pudo crear el directorio de configuración: {e}"))?;
    let path = dir.join("ip_profiles.json");
    let json = serde_json::to_string_pretty(&profiles)
        .map_err(|e| format!("Error al serializar perfiles: {e}"))?;
    std::fs::write(&path, json)
        .map_err(|e| format!("No se pudieron guardar los perfiles: {e}"))?;
    Ok(())
}

#[tauri::command]
async fn scan_host_ports(target: String, ports_spec: String) -> Result<PortScanReport, String> {
    cctv::scan_host_ports(&target, &ports_spec).await
}

#[tauri::command]
async fn discover_cctv_devices(include_subnet_sweep: bool) -> Result<Vec<CctvDevice>, String> {
    cctv::discover_cctv_devices(include_subnet_sweep).await
}

#[tauri::command]
async fn check_for_updates() -> Result<UpdateInfo, String> {
    updater::check_for_updates().await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(ScanState::default())
        .manage(PingState::default())
        .invoke_handler(tauri::generate_handler![
            list_network_adapters,
            apply_network_config,
            get_public_ip,
            get_platform_info,
            start_ip_scan,
            stop_ip_scan,
            open_external_url,
            save_csv_file,
            scan_wifi_networks,
            start_ping,
            stop_ping,
            load_ip_profiles,
            save_ip_profiles,
            scan_host_ports,
            discover_cctv_devices,
            check_for_updates
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar DataSolutions IT Tools");
}
