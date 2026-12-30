use crate::oui;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WifiNetwork {
    pub ssid: String,
    pub bssid: String,
    pub signal_percent: u8,
    pub rssi_dbm: i32,
    pub channel: u16,
    pub band: String,       // "2.4 GHz" | "5 GHz" | "6 GHz" | "—"
    pub radio_type: String, // e.g. "802.11ax", "802.11ac"
    pub security: String,   // "WPA3" | "WPA2" | "WPA" | "WEP" | "Abierta" | ...
    pub vendor: String,
}

fn infer_band_from_channel(channel: u16, band_hint: &str) -> String {
    let hint = band_hint.to_ascii_lowercase();
    if hint.contains("6 ghz") || hint.contains("6ghz") {
        return "6 GHz".to_string();
    }
    if hint.contains("5 ghz") || hint.contains("5ghz") {
        return "5 GHz".to_string();
    }
    if hint.contains("2.4") || hint.contains("2,4") {
        return "2.4 GHz".to_string();
    }
    if (1..=14).contains(&channel) {
        "2.4 GHz".to_string()
    } else if (32..=177).contains(&channel) {
        "5 GHz".to_string()
    } else if channel > 177 {
        "6 GHz".to_string()
    } else {
        "—".to_string()
    }
}

fn normalize_security(raw_auth: &str, raw_cipher: &str) -> String {
    let combined = format!(
        "{} {}",
        raw_auth.trim().to_ascii_uppercase(),
        raw_cipher.trim().to_ascii_uppercase()
    );
    if combined.contains("WPA3") && combined.contains("WPA2") {
        "WPA2/WPA3".to_string()
    } else if combined.contains("WPA3") || combined.contains("SAE") {
        "WPA3".to_string()
    } else if combined.contains("WPA2") {
        "WPA2".to_string()
    } else if combined.contains("WPA") {
        "WPA".to_string()
    } else if combined.contains("WEP") {
        "WEP".to_string()
    } else if combined.contains("OPEN")
        || combined.contains("ABIERTA")
        || combined.contains("NONE")
        || combined.contains("NINGUNA")
        || combined.trim().is_empty()
        || combined.trim() == "--"
    {
        "Abierta".to_string()
    } else {
        raw_auth.trim().to_string()
    }
}

fn percent_to_dbm(pct: u8) -> i32 {
    (pct as i32 / 2) - 100
}

#[allow(dead_code)]
fn dbm_to_percent(dbm: i32) -> u8 {
    ((dbm + 100) * 2).clamp(0, 100) as u8
}

fn normalize_bssid(raw: &str) -> String {
    let cleaned = raw.trim().replace('-', ":");
    let parts: Vec<&str> = cleaned.split(':').collect();
    if parts.len() == 6 && parts.iter().all(|p| !p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_hexdigit())) {
        return parts
            .iter()
            .filter_map(|p| u8::from_str_radix(p, 16).ok())
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":");
    }
    raw.trim().to_ascii_uppercase()
}

pub fn scan_networks() -> Result<Vec<WifiNetwork>, String> {
    #[cfg(target_os = "windows")]
    let mut list = windows_impl::scan_networks()?;

    #[cfg(target_os = "linux")]
    let mut list = linux_impl::scan_networks()?;

    #[cfg(target_os = "macos")]
    let mut list = macos_impl::scan_networks()?;

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    let mut list: Vec<WifiNetwork> = return Err("Sistema operativo no soportado para Wi-Fi Scanner.".to_string());

    // Sort strongest signal first, then by SSID
    list.sort_by(|a, b| {
        b.signal_percent
            .cmp(&a.signal_percent)
            .then_with(|| a.ssid.to_ascii_lowercase().cmp(&b.ssid.to_ascii_lowercase()))
    });

    Ok(list)
}

// ============================================================================
// WINDOWS IMPLEMENTATION (netsh wlan show networks mode=bssid)
// ============================================================================
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    pub fn scan_networks() -> Result<Vec<WifiNetwork>, String> {
        let output = Command::new("netsh")
            .args(["wlan", "show", "networks", "mode=bssid"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("No se pudo ejecutar netsh wlan: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined_lower = format!("{} {}", stdout.to_ascii_lowercase(), stderr.to_ascii_lowercase());

        if combined_lower.contains("no wireless interface")
            || combined_lower.contains("no hay ninguna interfaz inal")
            || combined_lower.contains("wlansvc")
            || combined_lower.contains("servicio de configuraci")
        {
            return Err(
                "No se detectó una placa Wi-Fi activa en este equipo (o el servicio WLAN está detenido)."
                    .to_string(),
            );
        }

        if combined_lower.contains("location permission")
            || combined_lower.contains("permiso de ubicaci")
            || combined_lower.contains("ubicaci") && combined_lower.contains("desactivad")
        {
            return Err(
                "Windows requiere activar los permisos de Ubicación (Configuración → Privacidad y seguridad → Ubicación) para listar redes Wi-Fi."
                    .to_string(),
            );
        }

        if !output.status.success() && stdout.trim().is_empty() {
            return Err(format!("Error al escanear redes Wi-Fi: {}", stderr.trim()));
        }

        let networks = parse_netsh_output(&stdout);

        if networks.is_empty() && combined_lower.contains("0 networks") {
            return Ok(Vec::new());
        }

        Ok(networks)
    }

    fn parse_netsh_output(text: &str) -> Vec<WifiNetwork> {
        let mut results = Vec::new();

        let mut current_ssid = String::new();
        let mut current_auth = String::new();
        let mut current_cipher = String::new();
        let mut in_ssid = false;

        let mut cur_bssid: Option<String> = None;
        let mut cur_signal: u8 = 0;
        let mut cur_channel: u16 = 0;
        let mut cur_band = String::new();
        let mut cur_radio = String::new();

        let flush_bssid = |bssid_opt: &mut Option<String>,
                           ssid: &str,
                           auth: &str,
                           cipher: &str,
                           signal: &mut u8,
                           channel: &mut u16,
                           band: &mut String,
                           radio: &mut String,
                           out: &mut Vec<WifiNetwork>| {
            if let Some(raw_bssid) = bssid_opt.take() {
                let bssid = normalize_bssid(&raw_bssid);
                let vendor = oui::lookup_vendor(&bssid);
                let resolved_band = infer_band_from_channel(*channel, band);
                out.push(WifiNetwork {
                    ssid: ssid.to_string(),
                    bssid,
                    signal_percent: *signal,
                    rssi_dbm: percent_to_dbm(*signal),
                    channel: *channel,
                    band: resolved_band,
                    radio_type: radio.clone(),
                    security: normalize_security(auth, cipher),
                    vendor,
                });
                *signal = 0;
                *channel = 0;
                band.clear();
                radio.clear();
            }
        };

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once(':') else {
                continue;
            };
            let key = raw_key.trim();
            let key_lower = key.to_ascii_lowercase();
            let val = raw_val.trim();

            // SSID header: e.g. "SSID 1 : MiRed" (must NOT match BSSID)
            if key_lower.starts_with("ssid ") && !key_lower.starts_with("bssid") {
                flush_bssid(
                    &mut cur_bssid,
                    &current_ssid,
                    &current_auth,
                    &current_cipher,
                    &mut cur_signal,
                    &mut cur_channel,
                    &mut cur_band,
                    &mut cur_radio,
                    &mut results,
                );
                in_ssid = true;
                current_ssid = val.to_string();
                current_auth.clear();
                current_cipher.clear();
                continue;
            }

            if !in_ssid {
                continue;
            }

            // BSSID header: e.g. "BSSID 1 : aa:bb:cc:dd:ee:ff"
            if key_lower.starts_with("bssid ") {
                flush_bssid(
                    &mut cur_bssid,
                    &current_ssid,
                    &current_auth,
                    &current_cipher,
                    &mut cur_signal,
                    &mut cur_channel,
                    &mut cur_band,
                    &mut cur_radio,
                    &mut results,
                );
                cur_bssid = Some(val.to_string());
                continue;
            }

            if cur_bssid.is_none() {
                // SSID-level attributes
                if key_lower.starts_with("authentication") || key_lower.starts_with("autenticaci") {
                    current_auth = val.to_string();
                } else if key_lower.starts_with("encryption") || key_lower.starts_with("cifrado") {
                    current_cipher = val.to_string();
                }
            } else {
                // BSSID-level attributes
                if key_lower.starts_with("signal")
                    || (key_lower.starts_with("se") && val.ends_with('%'))
                {
                    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(pct) = digits.parse::<u8>() {
                        cur_signal = pct.min(100);
                    }
                } else if key_lower.starts_with("channel") || key_lower.starts_with("canal") {
                    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(ch) = digits.parse::<u16>() {
                        cur_channel = ch;
                    }
                } else if key_lower == "band" || key_lower.starts_with("banda") {
                    cur_band = val.to_string();
                } else if key_lower.contains("radio") {
                    cur_radio = val.to_string();
                }
            }
        }

        flush_bssid(
            &mut cur_bssid,
            &current_ssid,
            &current_auth,
            &current_cipher,
            &mut cur_signal,
            &mut cur_channel,
            &mut cur_band,
            &mut cur_radio,
            &mut results,
        );

        results
    }
}

// ============================================================================
// LINUX IMPLEMENTATION (nmcli dev wifi list)
// ============================================================================
#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::process::Command;

    fn split_nmcli_line(line: &str) -> Vec<String> {
        let mut fields = Vec::new();
        let mut current = String::new();
        let mut chars = line.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(&next) = chars.peek() {
                    if next == ':' || next == '\\' {
                        current.push(next);
                        chars.next();
                        continue;
                    }
                }
                current.push(c);
            } else if c == ':' {
                fields.push(std::mem::take(&mut current));
            } else {
                current.push(c);
            }
        }
        fields.push(current);
        fields
    }

    pub fn scan_networks() -> Result<Vec<WifiNetwork>, String> {
        let output = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "SSID,BSSID,CHAN,FREQ,SIGNAL,SECURITY",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "yes",
            ])
            .output()
            .map_err(|e| format!("No se pudo ejecutar nmcli (verificá NetworkManager): {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!("Error al escanear Wi-Fi con nmcli: {stderr}"));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut results = Vec::new();

        for line in stdout.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let cols = split_nmcli_line(line);
            if cols.len() < 6 {
                continue;
            }

            let ssid = cols[0].trim().to_string();
            let bssid = normalize_bssid(&cols[1]);
            let channel = cols[2].trim().parse::<u16>().unwrap_or(0);
            let freq_str = cols[3].trim();
            let signal_percent = cols[4].trim().parse::<u8>().unwrap_or(0).min(100);
            let security_raw = cols[5..].join(":");

            let freq_mhz: u32 = freq_str
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse()
                .unwrap_or(0);
            let band_hint = if freq_mhz >= 5900 {
                "6 GHz"
            } else if freq_mhz >= 4900 {
                "5 GHz"
            } else if freq_mhz >= 2400 {
                "2.4 GHz"
            } else {
                ""
            };

            let vendor = oui::lookup_vendor(&bssid);
            results.push(WifiNetwork {
                ssid,
                bssid,
                signal_percent,
                rssi_dbm: percent_to_dbm(signal_percent),
                channel,
                band: infer_band_from_channel(channel, band_hint),
                radio_type: String::new(),
                security: normalize_security(&security_raw, ""),
                vendor,
            });
        }

        Ok(results)
    }
}

// ============================================================================
// MACOS IMPLEMENTATION (system_profiler SPAirPortDataType)
// ============================================================================
#[cfg(target_os = "macos")]
mod macos_impl {
    use super::*;
    use std::process::Command;

    pub fn scan_networks() -> Result<Vec<WifiNetwork>, String> {
        let output = Command::new("system_profiler")
            .args(["SPAirPortDataType"])
            .output()
            .map_err(|e| format!("No se pudo ejecutar system_profiler: {e}"))?;

        if !output.status.success() {
            return Err("No se pudieron consultar las redes Wi-Fi en macOS.".to_string());
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut results = Vec::new();
        let mut in_networks = false;

        let mut cur_ssid: Option<String> = None;
        let mut cur_phy = String::new();
        let mut cur_channel: u16 = 0;
        let mut cur_band = String::new();
        let mut cur_sec = String::new();
        let mut cur_dbm: i32 = -90;
        let mut cur_bssid = String::new();

        let flush = |ssid_opt: &mut Option<String>,
                     bssid: &mut String,
                     phy: &mut String,
                     channel: &mut u16,
                     band: &mut String,
                     sec: &mut String,
                     dbm: &mut i32,
                     out: &mut Vec<WifiNetwork>| {
            if let Some(ssid) = ssid_opt.take() {
                let norm_bssid = if bssid.is_empty() {
                    String::new()
                } else {
                    normalize_bssid(bssid)
                };
                let vendor = if norm_bssid.is_empty() {
                    String::new()
                } else {
                    oui::lookup_vendor(&norm_bssid)
                };
                out.push(WifiNetwork {
                    ssid,
                    bssid: norm_bssid,
                    signal_percent: dbm_to_percent(*dbm),
                    rssi_dbm: *dbm,
                    channel: *channel,
                    band: infer_band_from_channel(*channel, band),
                    radio_type: phy.clone(),
                    security: normalize_security(sec, ""),
                    vendor,
                });
                bssid.clear();
                phy.clear();
                *channel = 0;
                band.clear();
                sec.clear();
                *dbm = -90;
            }
        };

        for raw_line in stdout.lines() {
            let trimmed = raw_line.trim();
            if trimmed == "Other Local Wi-Fi Networks:" || trimmed == "Current Network Information:" {
                in_networks = true;
                continue;
            }
            if !in_networks || trimmed.is_empty() {
                continue;
            }

            // Network entry header ends with ':' and has no value
            if trimmed.ends_with(':') && !trimmed.contains(": ") {
                let name = trimmed.trim_end_matches(':');
                if !matches!(name, "awdl0" | "Interfaces" | "Wi-Fi") {
                    flush(
                        &mut cur_ssid,
                        &mut cur_bssid,
                        &mut cur_phy,
                        &mut cur_channel,
                        &mut cur_band,
                        &mut cur_sec,
                        &mut cur_dbm,
                        &mut results,
                    );
                    cur_ssid = Some(name.to_string());
                }
                continue;
            }

            if cur_ssid.is_none() {
                continue;
            }

            if let Some((k, v)) = trimmed.split_once(':') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if kl == "phy mode" {
                    cur_phy = val.to_string();
                } else if kl == "bssid" {
                    cur_bssid = val.to_string();
                } else if kl == "channel" {
                    let digits: String = val.chars().take_while(|c| c.is_ascii_digit()).collect();
                    cur_channel = digits.parse::<u16>().unwrap_or(0);
                    cur_band = val.to_string();
                } else if kl == "security" {
                    cur_sec = val.to_string();
                } else if kl == "signal / noise" {
                    if let Some(first) = val.split('/').next() {
                        let num: String = first
                            .trim()
                            .chars()
                            .take_while(|c| *c == '-' || c.is_ascii_digit())
                            .collect();
                        if let Ok(d) = num.parse::<i32>() {
                            cur_dbm = d;
                        }
                    }
                }
            }
        }

        flush(
            &mut cur_ssid,
            &mut cur_bssid,
            &mut cur_phy,
            &mut cur_channel,
            &mut cur_band,
            &mut cur_sec,
            &mut cur_dbm,
            &mut results,
        );

        Ok(results)
    }
}
