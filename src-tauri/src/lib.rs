mod network;

use network::{ApplyNetworkRequest, ApplyNetworkResponse, NetworkAdapter, PublicIpInfo};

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            list_network_adapters,
            apply_network_config,
            get_public_ip,
            get_platform_info
        ])
        .run(tauri::generate_context!())
        .expect("error al iniciar DataSolutions IT Tools");
}
