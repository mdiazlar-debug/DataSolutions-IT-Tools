use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
pub struct PingState {
    pub cancel_flag: Arc<AtomicBool>,
    pub is_running: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingSample {
    pub seq: u32,
    pub target: String,
    pub resolved_ip: Option<String>,
    pub latency_ms: Option<f64>,
    pub ttl: Option<u16>,
    pub status: String, // "ok" | "timeout"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingDone {
    pub sent: u32,
    pub cancelled: bool,
}

fn validate_target(raw: &str) -> Result<String, String> {
    let target = raw.trim();
    if target.is_empty() {
        return Err("Ingresá una IP o dominio de destino (ej. 8.8.8.8 o google.com).".to_string());
    }
    if target.len() > 253 {
        return Err("El destino ingresado es demasiado largo.".to_string());
    }
    if target.starts_with('-') {
        return Err("El destino no puede comenzar con '-'.".to_string());
    }
    let valid_chars = target
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'));
    if !valid_chars {
        return Err("El destino contiene caracteres no válidos. Usá solo IP o dominio.".to_string());
    }
    Ok(target.to_string())
}

pub fn start_ping(
    app: AppHandle,
    state: &PingState,
    target: &str,
    count: Option<u32>,
    interval_ms: u64,
) -> Result<(), String> {
    if state.is_running.load(Ordering::SeqCst) {
        return Err("Ya hay un monitoreo Ping en curso. Detenelo antes de iniciar otro.".to_string());
    }

    let clean_target = validate_target(target)?;
    let max_packets = count.filter(|&c| c > 0);
    let clamped_interval = interval_ms.clamp(500, 10_000);

    state.cancel_flag.store(false, Ordering::SeqCst);
    state.is_running.store(true, Ordering::SeqCst);

    let cancel_flag = Arc::clone(&state.cancel_flag);
    let is_running = Arc::clone(&state.is_running);

    tauri::async_runtime::spawn(async move {
        let mut seq: u32 = 0;

        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            if let Some(limit) = max_packets {
                if seq >= limit {
                    break;
                }
            }

            seq += 1;
            let iter_start = Instant::now();
            let probe = ping_once(&clean_target).await;

            if cancel_flag.load(Ordering::Relaxed) {
                seq -= 1;
                break;
            }

            let sample = match probe {
                Some((latency_ms, ttl, resolved_ip)) => PingSample {
                    seq,
                    target: clean_target.clone(),
                    resolved_ip,
                    latency_ms: Some(latency_ms),
                    ttl,
                    status: "ok".to_string(),
                },
                None => PingSample {
                    seq,
                    target: clean_target.clone(),
                    resolved_ip: None,
                    latency_ms: None,
                    ttl: None,
                    status: "timeout".to_string(),
                },
            };

            let _ = app.emit("ping-sample", sample);

            // If we just sent the final packet of a fixed count, exit immediately without waiting
            if let Some(limit) = max_packets {
                if seq >= limit {
                    break;
                }
            }

            // Sleep remaining interval in 50ms slices so Stop is instant
            let elapsed = iter_start.elapsed().as_millis() as u64;
            let mut remaining = clamped_interval.saturating_sub(elapsed);
            while remaining > 0 && !cancel_flag.load(Ordering::Relaxed) {
                let step = remaining.min(50);
                tokio::time::sleep(Duration::from_millis(step)).await;
                remaining = remaining.saturating_sub(step);
            }
        }

        let cancelled = cancel_flag.load(Ordering::Relaxed);
        is_running.store(false, Ordering::SeqCst);

        let _ = app.emit(
            "ping-done",
            PingDone {
                sent: seq,
                cancelled,
            },
        );
    });

    Ok(())
}

pub fn stop_ping(state: &PingState) {
    state.cancel_flag.store(true, Ordering::SeqCst);
}

async fn ping_once(target: &str) -> Option<(f64, Option<u16>, Option<String>)> {
    let target_owned = target.to_string();
    let start = Instant::now();

    let output = tokio::time::timeout(
        Duration::from_millis(2500),
        tokio::task::spawn_blocking(move || {
            let mut cmd = std::process::Command::new("ping");

            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                cmd.args(["-n", "1", "-w", "1500", &target_owned]);
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            #[cfg(target_os = "linux")]
            {
                cmd.args(["-c", "1", "-W", "2", &target_owned]);
            }
            #[cfg(target_os = "macos")]
            {
                cmd.args(["-c", "1", "-t", "2", &target_owned]);
            }

            cmd.output()
        }),
    )
    .await
    .ok()?
    .ok()?
    .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lower = stdout.to_ascii_lowercase();

    // Valid echo reply contains "ttl=" (both Spanish & English on Windows/Linux/macOS)
    if !lower.contains("ttl=") {
        return None;
    }

    let latency_ms = parse_latency_ms(&lower)
        .unwrap_or_else(|| (start.elapsed().as_millis().max(1)) as f64);
    let ttl = parse_ttl(&lower);
    let resolved_ip = parse_resolved_ip(&stdout);

    Some((latency_ms, ttl, resolved_ip))
}

fn parse_latency_ms(lower: &str) -> Option<f64> {
    for marker in ["tiempo<", "time<", "tiempo=", "time="] {
        if let Some(idx) = lower.find(marker) {
            let rest = lower[idx + marker.len()..].trim_start();
            let num_str: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(val) = num_str.parse::<f64>() {
                if marker.ends_with('<') && val <= 1.0 {
                    return Some(0.5);
                }
                return Some((val * 10.0).round() / 10.0);
            }
        }
    }
    None
}

fn parse_ttl(lower: &str) -> Option<u16> {
    let idx = lower.find("ttl=")?;
    let rest = lower[idx + 4..].trim_start();
    let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    num_str.parse::<u16>().ok()
}

fn parse_resolved_ip(stdout: &str) -> Option<String> {
    // Windows: "Haciendo ping a google.com [142.250.219.142]" or "Pinging google.com [142.250.219.142]"
    // Linux/macOS: "PING google.com (142.250.219.142)"
    let first_line = stdout.lines().find(|l| !l.trim().is_empty())?;
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(start) = first_line.find(open) {
            if let Some(end) = first_line[start + 1..].find(close) {
                let candidate = first_line[start + 1..start + 1 + end].trim();
                if candidate.parse::<std::net::IpAddr>().is_ok() {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    None
}
