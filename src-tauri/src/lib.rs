mod network;
mod oui;
mod scanner;
mod wifi;

use network::{ApplyNetworkRequest, ApplyNetworkResponse, NetworkAdapter, PublicIpInfo};
use scanner::{ScanStarted, ScanState};
use tauri::{AppHandle, State};
use wifi::WifiNetwork;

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(ScanState::default())
        .invoke_handler(tauri::generate_handler![
            list_network_adapters,
            apply_network_config,
            get_public_ip,
            get_platform_info,
            start_ip_scan,
            stop_ip_scan,
            open_external_url,
            save_csv_file,
            scan_wifi_networks
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar DataSolutions IT Tools");
}
