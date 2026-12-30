use crate::network;
use crate::oui;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

const PROBE_PORTS: &[u16] = &[80, 443, 22, 554, 8000, 8081, 8291, 3389, 445];
const MAX_CONCURRENCY: usize = 48;
const MAX_SCAN_HOSTS: usize = 1024;

#[derive(Default)]
pub struct ScanState {
    pub cancel_flag: Arc<AtomicBool>,
    pub is_running: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStarted {
    pub total_hosts: usize,
    pub start_ip: String,
    pub end_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScannedHost {
    pub ip: String,
    pub ip_num: u32,
    pub latency_ms: Option<u32>,
    pub hostname: String,
    pub mac: String,
    pub vendor: String,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub scanned: usize,
    pub total: usize,
    pub found: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanArpEntry {
    pub ip: String,
    pub mac: String,
    pub vendor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanDone {
    pub scanned: usize,
    pub total: usize,
    pub found: usize,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

/// Parses CIDR (`192.168.1.0/24`), dash range (`192.168.1.1 - 192.168.1.254` or `192.168.1.1-50`),
/// or a single IPv4 address (`192.168.1.1`).
pub fn parse_ip_range(raw: &str) -> Result<Vec<Ipv4Addr>, String> {
    let input = raw.trim();
    if input.is_empty() {
        return Err("Ingresá un rango de red válido (ej. 192.168.1.0/24).".to_string());
    }

    // 1) CIDR format: a.b.c.d/prefix
    if let Some((ip_str, prefix_str)) = input.split_once('/') {
        let base_ip: Ipv4Addr = ip_str
            .trim()
            .parse()
            .map_err(|_| format!("IP base inválida en CIDR: '{}'", ip_str.trim()))?;
        let prefix: u32 = prefix_str
            .trim()
            .parse()
            .map_err(|_| format!("Prefijo CIDR inválido: '/{}'", prefix_str.trim()))?;
        if prefix > 32 {
            return Err("El prefijo CIDR debe estar entre /0 y /32.".to_string());
        }
        if prefix < 22 {
            return Err(format!(
                "El rango /{prefix} es demasiado grande. Usá /22 o más específico (máx. {MAX_SCAN_HOSTS} hosts)."
            ));
        }

        let ip_u32 = u32::from(base_ip);
        let mask = if prefix == 0 {
            0u32
        } else {
            !0u32 << (32 - prefix)
        };
        let network = ip_u32 & mask;
        let broadcast = network | !mask;

        if prefix >= 31 {
            let mut ips = Vec::new();
            for n in network..=broadcast {
                ips.push(Ipv4Addr::from(n));
            }
            return Ok(ips);
        }

        let first = network + 1;
        let last = broadcast - 1;
        let count = (last - first + 1) as usize;
        if count > MAX_SCAN_HOSTS {
            return Err(format!("El rango excede el máximo de {MAX_SCAN_HOSTS} hosts."));
        }
        return Ok((first..=last).map(Ipv4Addr::from).collect());
    }

    // 2) Range format: a.b.c.d - e.f.g.h  OR  a.b.c.d - end_octet
    if let Some((left, right)) = input.split_once('-') {
        let start_ip: Ipv4Addr = left
            .trim()
            .parse()
            .map_err(|_| format!("IP inicial inválida: '{}'", left.trim()))?;
        let right_trim = right.trim();
        let end_ip: Ipv4Addr = if let Ok(full) = right_trim.parse::<Ipv4Addr>() {
            full
        } else if let Ok(last_octet) = right_trim.parse::<u8>() {
            let octs = start_ip.octets();
            Ipv4Addr::new(octs[0], octs[1], octs[2], last_octet)
        } else {
            return Err(format!("IP final inválida: '{right_trim}'"));
        };

        let s = u32::from(start_ip);
        let e = u32::from(end_ip);
        if e < s {
            return Err("La IP final debe ser mayor o igual a la IP inicial.".to_string());
        }
        let count = (e - s + 1) as usize;
        if count > MAX_SCAN_HOSTS {
            return Err(format!(
                "El rango tiene {count} IPs (máximo permitido: {MAX_SCAN_HOSTS})."
            ));
        }
        return Ok((s..=e).map(Ipv4Addr::from).collect());
    }

    // 3) Single IP
    let single: Ipv4Addr = input.parse().map_err(|_| {
        format!(
            "Formato de rango no reconocido: '{input}'. Usá 192.168.1.0/24 o 192.168.1.1 - 192.168.1.254."
        )
    })?;
    Ok(vec![single])
}

/// Starts a background concurrent IP scan, streaming events to the frontend.
pub fn start_scan(
    app: AppHandle,
    state: &ScanState,
    range: &str,
) -> Result<ScanStarted, String> {
    if state.is_running.load(Ordering::SeqCst) {
        return Err("Ya hay un escaneo en curso. Detenelo antes de iniciar uno nuevo.".to_string());
    }

    let targets = parse_ip_range(range)?;
    if targets.is_empty() {
        return Err("El rango especificado no contiene direcciones IP escaneables.".to_string());
    }

    let total = targets.len();
    let start_ip = targets.first().unwrap().to_string();
    let end_ip = targets.last().unwrap().to_string();

    state.cancel_flag.store(false, Ordering::SeqCst);
    state.is_running.store(true, Ordering::SeqCst);

    let cancel_flag = Arc::clone(&state.cancel_flag);
    let is_running = Arc::clone(&state.is_running);

    tauri::async_runtime::spawn(async move {
        let started_at = Instant::now();
        let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENCY));
        let scanned_count = Arc::new(AtomicUsize::new(0));
        let found_count = Arc::new(AtomicUsize::new(0));
        let discovered_ips = Arc::new(tokio::sync::Mutex::new(HashSet::<String>::new()));

        let target_set: HashSet<String> = targets.iter().map(|ip| ip.to_string()).collect();

        // Read local interface IPs -> MACs so the PC's own IP always includes its real MAC
        let local_macs = Arc::new(
            tokio::task::spawn_blocking(read_local_interface_macs)
                .await
                .unwrap_or_default(),
        );
        let local_hostname = Arc::new(get_local_hostname());

        // Initial ARP snapshot
        let initial_arp = tokio::task::spawn_blocking(read_arp_table)
            .await
            .unwrap_or_default();
        let arp_cache = Arc::new(tokio::sync::RwLock::new(initial_arp));

        let mut handles = Vec::with_capacity(total);

        for ip in targets {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }

            let permit = match semaphore.clone().acquire_owned().await {
                Ok(p) => p,
                Err(_) => break,
            };

            if cancel_flag.load(Ordering::Relaxed) {
                drop(permit);
                break;
            }

            let app_c = app.clone();
            let cancel_c = Arc::clone(&cancel_flag);
            let scanned_c = Arc::clone(&scanned_count);
            let found_c = Arc::clone(&found_count);
            let arp_c = Arc::clone(&arp_cache);
            let local_macs_c = Arc::clone(&local_macs);
            let local_host_c = Arc::clone(&local_hostname);
            let discovered_c = Arc::clone(&discovered_ips);

            handles.push(tokio::spawn(async move {
                let _permit = permit;
                if cancel_c.load(Ordering::Relaxed) {
                    return;
                }

                let ip_str = ip.to_string();
                let own_mac = local_macs_c.get(&ip_str).cloned();
                let is_local_ip = own_mac.is_some();

                let probe = probe_host(ip).await;
                let is_alive = probe.ping_ms.is_some()
                    || !probe.open_ports.is_empty()
                    || probe.arp_mac.is_some()
                    || is_local_ip;

                if is_alive && !cancel_c.load(Ordering::Relaxed) {
                    let latency_ms = probe.ping_ms.or(probe.tcp_ms).or(probe.arp_ms);

                    // Priority for MAC: local interface MAC > SendARP MAC > cached ARP table > fresh ARP read
                    let mut mac = own_mac.or(probe.arp_mac).unwrap_or_default();
                    if mac.is_empty() {
                        let map = arp_c.read().await;
                        if let Some(m) = map.get(&ip_str) {
                            mac = m.clone();
                        }
                    }
                    if mac.is_empty() {
                        if let Ok(fresh) = tokio::task::spawn_blocking(read_arp_table).await {
                            if let Some(m) = fresh.get(&ip_str) {
                                mac = m.clone();
                            }
                            let mut map = arp_c.write().await;
                            *map = fresh;
                        }
                    }

                    let vendor = if mac.is_empty() {
                        String::new()
                    } else {
                        oui::lookup_vendor(&mac)
                    };

                    let hostname = if is_local_ip && !local_host_c.is_empty() {
                        local_host_c.as_ref().clone()
                    } else {
                        resolve_hostname(ip).await
                    };

                    {
                        let mut set = discovered_c.lock().await;
                        set.insert(ip_str.clone());
                    }
                    found_c.fetch_add(1, Ordering::Relaxed);

                    let host = ScannedHost {
                        ip: ip_str,
                        ip_num: u32::from(ip),
                        latency_ms,
                        hostname,
                        mac,
                        vendor,
                        ports: probe.open_ports,
                    };
                    let _ = app_c.emit("ip-scan-host", host);
                }

                let done_now = scanned_c.fetch_add(1, Ordering::Relaxed) + 1;
                if total <= 64 || done_now % 2 == 0 || done_now == total {
                    let _ = app_c.emit(
                        "ip-scan-progress",
                        ScanProgress {
                            scanned: done_now,
                            total,
                            found: found_c.load(Ordering::Relaxed),
                        },
                    );
                }
            }));
        }

        for h in handles {
            let _ = h.await;
        }

        // Final Layer-2 ARP table sweep:
        // 1) Discover any IP within the scanned range that is present in the ARP table with a valid unicast MAC
        //    even if it blocked ICMP ping and had no open TCP ports.
        // 2) Backfill MAC/vendor on any already-discovered host missing its MAC.
        if !cancel_flag.load(Ordering::Relaxed) {
            if let Ok(mut final_arp) = tokio::task::spawn_blocking(read_arp_table).await {
                for (ip_str, mac) in local_macs.iter() {
                    final_arp.entry(ip_str.clone()).or_insert_with(|| mac.clone());
                }

                let already = discovered_ips.lock().await.clone();
                let mut arp_entries = Vec::with_capacity(final_arp.len());

                for (ip_str, mac) in final_arp {
                    let vendor = oui::lookup_vendor(&mac);
                    if target_set.contains(&ip_str) && !already.contains(&ip_str) {
                        if let Ok(ip_addr) = ip_str.parse::<Ipv4Addr>() {
                            let hostname = if local_macs.contains_key(&ip_str) && !local_hostname.is_empty() {
                                local_hostname.as_ref().clone()
                            } else {
                                resolve_hostname(ip_addr).await
                            };
                            found_count.fetch_add(1, Ordering::Relaxed);
                            let host = ScannedHost {
                                ip: ip_str.clone(),
                                ip_num: u32::from(ip_addr),
                                latency_ms: None,
                                hostname,
                                mac: mac.clone(),
                                vendor: vendor.clone(),
                                ports: Vec::new(),
                            };
                            let _ = app.emit("ip-scan-host", host);
                        }
                    }
                    arp_entries.push(ScanArpEntry {
                        ip: ip_str,
                        mac,
                        vendor,
                    });
                }

                let _ = app.emit("ip-scan-arp-refresh", arp_entries);
            }
        }

        let cancelled = cancel_flag.load(Ordering::Relaxed);
        let scanned = scanned_count.load(Ordering::Relaxed);
        let found = found_count.load(Ordering::Relaxed);

        is_running.store(false, Ordering::SeqCst);

        let _ = app.emit(
            "ip-scan-done",
            ScanDone {
                scanned,
                total,
                found,
                cancelled,
                elapsed_ms: started_at.elapsed().as_millis() as u64,
            },
        );
    });

    Ok(ScanStarted {
        total_hosts: total,
        start_ip,
        end_ip,
    })
}

pub fn stop_scan(state: &ScanState) {
    state.cancel_flag.store(true, Ordering::SeqCst);
}

struct HostProbeResult {
    ping_ms: Option<u32>,
    open_ports: Vec<u16>,
    tcp_ms: Option<u32>,
    arp_mac: Option<String>,
    arp_ms: Option<u32>,
}

/// Probes a host concurrently using Layer-2 ARP, ICMP ping, and fast TCP probes on IT/CCTV/IoT ports.
async fn probe_host(ip: Ipv4Addr) -> HostProbeResult {
    let arp_handle = tokio::spawn(probe_arp_l2(ip));
    let ping_handle = tokio::spawn(ping_host(ip));
    let tcp_handle = tokio::spawn(probe_tcp_ports(ip));

    let (arp_mac, arp_ms) = arp_handle.await.ok().flatten().map_or((None, None), |(m, ms)| {
        (Some(m), Some(ms))
    });
    let ping_ms = ping_handle.await.ok().flatten();
    let (open_ports, tcp_ms) = tcp_handle.await.unwrap_or_else(|_| (Vec::new(), None));

    HostProbeResult {
        ping_ms,
        open_ports,
        tcp_ms,
        arp_mac,
        arp_ms,
    }
}

/// Layer-2 ARP probe:
/// - Windows: native `SendARP` (`iphlpapi.dll`) directly resolves MACs of local hosts even behind strict firewalls.
/// - Linux/macOS: sends a tiny UDP packet to port 9 to nudge the OS kernel to issue an ARP request into the ARP table.
async fn probe_arp_l2(ip: Ipv4Addr) -> Option<(String, u32)> {
    #[cfg(target_os = "windows")]
    {
        tokio::time::timeout(
            Duration::from_millis(1200),
            tokio::task::spawn_blocking(move || windows_send_arp(ip)),
        )
        .await
        .ok()?
        .ok()?
    }

    #[cfg(not(target_os = "windows"))]
    {
        // Trigger kernel ARP resolution without waiting for a reply
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
                let _ = sock.set_nonblocking(true);
                let _ = sock.send_to(&[0u8], SocketAddr::new(IpAddr::V4(ip), 9));
            }
        })
        .await;
        None
    }
}

#[cfg(target_os = "windows")]
fn windows_send_arp(ip: Ipv4Addr) -> Option<(String, u32)> {
    #[link(name = "iphlpapi")]
    extern "system" {
        fn SendARP(
            dest_ip: u32,
            src_ip: u32,
            mac_addr: *mut u8,
            phy_addr_len: *mut u32,
        ) -> u32;
    }

    let dest_ip = u32::from_ne_bytes(ip.octets());
    let mut mac = [0u8; 6];
    let mut mac_len: u32 = 6;
    let start = Instant::now();
    let res = unsafe { SendARP(dest_ip, 0, mac.as_mut_ptr(), &mut mac_len) };
    if res == 0 && mac_len == 6 && is_valid_unicast_mac_bytes(&mac) {
        let mac_str = format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
        );
        return Some((mac_str, start.elapsed().as_millis().max(1) as u32));
    }
    None
}

async fn probe_tcp_ports(ip: Ipv4Addr) -> (Vec<u16>, Option<u32>) {
    let mut join_set = tokio::task::JoinSet::new();
    for &port in PROBE_PORTS {
        let addr = SocketAddr::new(IpAddr::V4(ip), port);
        join_set.spawn(async move {
            let start = Instant::now();
            match tokio::time::timeout(Duration::from_millis(380), TcpStream::connect(addr)).await {
                Ok(Ok(_stream)) => Some((port, start.elapsed().as_millis().max(1) as u32)),
                _ => None,
            }
        });
    }

    let mut ports = Vec::new();
    let mut min_rtt: Option<u32> = None;
    while let Some(res) = join_set.join_next().await {
        if let Ok(Some((port, rtt))) = res {
            ports.push(port);
            min_rtt = Some(match min_rtt {
                Some(prev) => prev.min(rtt),
                None => rtt,
            });
        }
    }
    ports.sort_unstable();
    (ports, min_rtt)
}

async fn ping_host(ip: Ipv4Addr) -> Option<u32> {
    let ip_str = ip.to_string();
    let start = Instant::now();

    let output = tokio::time::timeout(
        Duration::from_millis(1800),
        tokio::task::spawn_blocking(move || {
            let mut cmd = std::process::Command::new("ping");

            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x08000000;
                // 1000ms timeout gives Wi-Fi IoT devices (SonOff / ESP32) in power-save mode time to wake up
                cmd.args(["-n", "1", "-w", "1000", &ip_str]);
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            #[cfg(target_os = "linux")]
            {
                cmd.args(["-c", "1", "-W", "1", &ip_str]);
            }
            #[cfg(target_os = "macos")]
            {
                cmd.args(["-c", "1", "-t", "1", &ip_str]);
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
    // Valid ping replies always include "TTL=" (case-insensitive) in both Spanish & English Windows/Linux/macOS.
    // This avoids false positives when Windows exits 0 with "Host de destino inaccesible" / "Destination host unreachable".
    let lower = stdout.to_ascii_lowercase();
    if lower.contains("ttl=") {
        if let Some(parsed) = parse_ping_latency(&lower) {
            return Some(parsed);
        }
        return Some(start.elapsed().as_millis().max(1) as u32);
    }

    None
}

fn parse_ping_latency(lower_output: &str) -> Option<u32> {
    // Matches Spanish and English variants:
    // "time=2ms", "tiempo=2ms", "time<1ms", "tiempo<1ms", "tiempo<1m", "time=1.42 ms", "tiempo= 12ms"
    for marker in ["tiempo<", "time<", "tiempo=", "time="] {
        if let Some(idx) = lower_output.find(marker) {
            let rest = lower_output[idx + marker.len()..].trim_start();
            let num_str: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(val) = num_str.parse::<f32>() {
                return Some(val.round().max(1.0) as u32);
            }
        }
    }
    None
}

// ============================================================================
// MAC Validation, Local Interface MACs & Cross-platform ARP table reader
// ============================================================================
fn is_valid_unicast_mac_bytes(mac: &[u8; 6]) -> bool {
    // Reject all-zero, broadcast FF:FF:FF:FF:FF:FF, and multicast MACs (LSB of first byte == 1)
    if mac.iter().all(|&b| b == 0) || mac.iter().all(|&b| b == 0xFF) {
        return false;
    }
    if (mac[0] & 0x01) != 0 {
        return false;
    }
    true
}

fn normalize_mac(raw: &str) -> Option<String> {
    let cleaned = raw.trim().replace('-', ":");
    let parts: Vec<&str> = cleaned.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut bytes = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        if p.is_empty() || p.len() > 2 || !p.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        bytes[i] = u8::from_str_radix(p, 16).ok()?;
    }
    if !is_valid_unicast_mac_bytes(&bytes) {
        return None;
    }
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    ))
}

fn read_local_interface_macs() -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(adapters) = network::list_adapters() {
        for a in adapters {
            if !a.ip_address.is_empty() {
                if let Some(mac) = normalize_mac(&a.mac_address) {
                    map.insert(a.ip_address, mac);
                }
            }
        }
    }
    map
}

fn read_arp_table() -> HashMap<String, String> {
    let mut map = HashMap::new();

    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = std::fs::read_to_string("/proc/net/arp") {
            for line in content.lines().skip(1) {
                let cols: Vec<&str> = line.split_whitespace().collect();
                if cols.len() >= 4 {
                    // Column 2 is flags: 0x0 means incomplete
                    if cols[2] != "0x0" && cols[0].parse::<Ipv4Addr>().is_ok() {
                        if let Some(mac) = normalize_mac(cols[3]) {
                            map.insert(cols[0].to_string(), mac);
                        }
                    }
                }
            }
            if !map.is_empty() {
                return map;
            }
        }
    }

    let mut cmd = std::process::Command::new("arp");
    cmd.arg("-a");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Ok(out) = cmd.output() {
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let lower_line = line.to_ascii_lowercase();
            if lower_line.contains("incomplete") || lower_line.contains("incompleto") {
                continue;
            }

            let tokens: Vec<&str> = line.split_whitespace().collect();
            let mut found_ip: Option<String> = None;
            let mut found_mac: Option<String> = None;

            for tok in tokens {
                let trimmed = tok.trim_matches(|c| c == '(' || c == ')');
                if found_ip.is_none() && trimmed.parse::<Ipv4Addr>().is_ok() {
                    found_ip = Some(trimmed.to_string());
                } else if found_mac.is_none() && (trimmed.contains('-') || trimmed.contains(':')) {
                    if let Some(m) = normalize_mac(trimmed) {
                        found_mac = Some(m);
                    }
                }
            }

            if let (Some(ip), Some(mac)) = (found_ip, found_mac) {
                map.entry(ip).or_insert(mac);
            }
        }
    }

    map
}

// ============================================================================
// Multi-protocol Hostname Resolution Cascade (Local OS -> NBNS -> mDNS -> rDNS)
// ============================================================================
fn clean_hostname(raw: &str, ip_str: &str) -> String {
    let mut name = raw
        .trim()
        .trim_end_matches('.')
        .trim()
        .to_string();

    // Strip `.local` suffix for cleaner display (case-insensitive)
    if name.len() > 6 && name[name.len() - 6..].eq_ignore_ascii_case(".local") {
        name.truncate(name.len() - 6);
    }

    let cleaned = name.trim().to_string();
    if cleaned.is_empty() || cleaned == ip_str {
        return String::new();
    }
    cleaned
}

fn get_local_hostname() -> String {
    for var in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }

    #[cfg(target_os = "linux")]
    if let Ok(content) = std::fs::read_to_string("/etc/hostname") {
        let trimmed = content.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    let mut cmd = std::process::Command::new("hostname");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return clean_hostname(&s, "");
            }
        }
    }

    String::new()
}

/// Resolves an active host's name concurrently via NBNS (UDP 137), mDNS PTR (UDP 5353),
/// and Reverse DNS (`getnameinfo`), each bounded to ~450-500ms so scanning stays fast.
async fn resolve_hostname(ip: Ipv4Addr) -> String {
    let ip_str = ip.to_string();

    let nbns_handle = tokio::spawn(query_nbns_name(ip));
    let mdns_handle = tokio::spawn(query_mdns_ptr(ip));
    let rdns_handle = tokio::spawn(async move {
        tokio::time::timeout(
            Duration::from_millis(500),
            tokio::task::spawn_blocking(move || native_reverse_dns(ip)),
        )
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten()
    });

    // Priority: NBNS (Windows/Samba/NAS) -> mDNS (.local IoT/TV/Linux/macOS) -> rDNS (Router DNS)
    if let Ok(Some(name)) = nbns_handle.await {
        let cleaned = clean_hostname(&name, &ip_str);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    if let Ok(Some(name)) = mdns_handle.await {
        let cleaned = clean_hostname(&name, &ip_str);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }
    if let Ok(Some(name)) = rdns_handle.await {
        let cleaned = clean_hostname(&name, &ip_str);
        if !cleaned.is_empty() {
            return cleaned;
        }
    }

    String::new()
}

/// NetBIOS Name Service (NBNS - UDP 137) Node Status Request (NBSTAT, RFC 1002).
async fn query_nbns_name(ip: Ipv4Addr) -> Option<String> {
    // 50-byte standard NBSTAT query for wildcard "*"
    const NBSTAT_REQ: [u8; 50] = [
        0x13, 0x37, // Transaction ID
        0x00, 0x00, // Flags: standard query
        0x00, 0x01, // Questions: 1
        0x00, 0x00, // Answer RRs: 0
        0x00, 0x00, // Authority RRs: 0
        0x00, 0x00, // Additional RRs: 0
        0x20, // Name length (32)
        b'C', b'K', b'A', b'A', b'A', b'A', b'A', b'A',
        b'A', b'A', b'A', b'A', b'A', b'A', b'A', b'A',
        b'A', b'A', b'A', b'A', b'A', b'A', b'A', b'A',
        b'A', b'A', b'A', b'A', b'A', b'A', b'A', b'A',
        0x00, // End of name
        0x00, 0x21, // Type: NBSTAT (33)
        0x00, 0x01, // Class: IN (1)
    ];

    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let target = SocketAddr::new(IpAddr::V4(ip), 137);
    sock.send_to(&NBSTAT_REQ, target).await.ok()?;

    let mut buf = [0u8; 1024];
    let (len, _) = tokio::time::timeout(Duration::from_millis(450), sock.recv_from(&mut buf))
        .await
        .ok()?
        .ok()?;

    parse_nbstat_response(&buf[..len])
}

fn parse_nbstat_response(pkt: &[u8]) -> Option<String> {
    if pkt.len() < 57 {
        return None;
    }
    // Skip 12-byte header, then skip answer name
    let mut pos = 12;
    while pos < pkt.len() {
        let len = pkt[pos];
        if len == 0 {
            pos += 1;
            break;
        }
        if (len & 0xC0) == 0xC0 {
            pos += 2;
            break;
        }
        pos += 1 + (len as usize);
    }
    // Skip TYPE(2) + CLASS(2) + TTL(4) + RDLENGTH(2) = 10 bytes
    pos += 10;
    if pos >= pkt.len() {
        return None;
    }
    let num_names = pkt[pos] as usize;
    pos += 1;

    let mut fallback: Option<String> = None;
    for _ in 0..num_names {
        if pos + 18 > pkt.len() {
            break;
        }
        let raw_name = &pkt[pos..pos + 15];
        let suffix = pkt[pos + 15];
        let flags = u16::from_be_bytes([pkt[pos + 16], pkt[pos + 17]]);
        pos += 18;

        let is_group = (flags & 0x8000) != 0;
        if is_group {
            continue;
        }

        let name: String = raw_name
            .iter()
            .map(|&b| if (0x20..=0x7E).contains(&b) { b as char } else { ' ' })
            .collect::<String>()
            .trim()
            .to_string();

        if name.is_empty() || name.starts_with("__MSBROWSE__") || name.starts_with("IS~") {
            continue;
        }

        // Suffix 0x00 = Workstation Service (primary hostname), 0x20 = File Server Service
        if suffix == 0x00 {
            return Some(name);
        }
        if suffix == 0x20 && fallback.is_none() {
            fallback = Some(name);
        }
    }
    fallback
}

/// mDNS Reverse PTR query (UDP 5353) for `<d>.<c>.<b>.<a>.in-addr.arpa` with QU bit set.
async fn query_mdns_ptr(ip: Ipv4Addr) -> Option<String> {
    let octs = ip.octets();
    let labels = [
        octs[3].to_string(),
        octs[2].to_string(),
        octs[1].to_string(),
        octs[0].to_string(),
        "in-addr".to_string(),
        "arpa".to_string(),
    ];

    let mut pkt = Vec::with_capacity(64);
    // DNS Header: ID=0, Flags=0, QDCOUNT=1, AN/NS/AR=0
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in &labels {
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0x00); // root label
    pkt.extend_from_slice(&[0x00, 0x0C]); // QTYPE: PTR (12)
    pkt.extend_from_slice(&[0x80, 0x01]); // QCLASS: IN (1) + QU unicast-response bit (0x8000)

    let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.ok()?;
    let target = SocketAddr::new(IpAddr::V4(ip), 5353);
    sock.send_to(&pkt, target).await.ok()?;

    let mut buf = [0u8; 1024];
    let (len, _) = tokio::time::timeout(Duration::from_millis(450), sock.recv_from(&mut buf))
        .await
        .ok()?
        .ok()?;

    parse_dns_ptr_response(&buf[..len])
}

fn parse_dns_ptr_response(pkt: &[u8]) -> Option<String> {
    if pkt.len() < 12 {
        return None;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    if ancount == 0 {
        return None;
    }

    let mut pos = 12;
    // Skip questions
    for _ in 0..qdcount {
        pos = skip_dns_name(pkt, pos)?;
        pos += 4; // QTYPE + QCLASS
        if pos > pkt.len() {
            return None;
        }
    }

    // Parse answers looking for PTR (type 12)
    for _ in 0..ancount {
        pos = skip_dns_name(pkt, pos)?;
        if pos + 10 > pkt.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([pkt[pos], pkt[pos + 1]]);
        let rdlen = u16::from_be_bytes([pkt[pos + 8], pkt[pos + 9]]) as usize;
        pos += 10;
        if pos + rdlen > pkt.len() {
            return None;
        }
        if rtype == 12 {
            if let Some(name) = read_dns_name(pkt, pos, 0) {
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
        pos += rdlen;
    }

    None
}

fn skip_dns_name(pkt: &[u8], mut pos: usize) -> Option<usize> {
    let mut jumps = 0;
    while pos < pkt.len() {
        let len = pkt[pos];
        if len == 0 {
            return Some(pos + 1);
        }
        if (len & 0xC0) == 0xC0 {
            return if pos + 2 <= pkt.len() { Some(pos + 2) } else { None };
        }
        pos += 1 + (len as usize);
        jumps += 1;
        if jumps > 64 {
            return None;
        }
    }
    None
}

fn read_dns_name(pkt: &[u8], mut pos: usize, depth: u8) -> Option<String> {
    if depth > 8 {
        return None;
    }
    let mut labels = Vec::new();
    while pos < pkt.len() {
        let len = pkt[pos];
        if len == 0 {
            break;
        }
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (pkt[pos + 1] as usize);
            if let Some(suffix) = read_dns_name(pkt, ptr, depth + 1) {
                if !suffix.is_empty() {
                    labels.push(suffix);
                }
            }
            break;
        }
        let start = pos + 1;
        let end = start + (len as usize);
        if end > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[start..end]).to_string());
        pos = end;
    }
    Some(labels.join("."))
}

#[cfg(target_os = "windows")]
fn native_reverse_dns(ip: Ipv4Addr) -> Option<String> {
    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    #[link(name = "ws2_32")]
    extern "system" {
        fn getnameinfo(
            sa: *const SockAddrIn,
            salen: i32,
            host: *mut u8,
            hostlen: u32,
            serv: *mut u8,
            servlen: u32,
            flags: i32,
        ) -> i32;
    }

    const AF_INET: u16 = 2;
    const NI_NAMEREQD: i32 = 0x04;

    let sa = SockAddrIn {
        sin_family: AF_INET,
        sin_port: 0,
        sin_addr: ip.octets(),
        sin_zero: [0; 8],
    };
    let mut host_buf = [0u8; 256];
    let rc = unsafe {
        getnameinfo(
            &sa as *const SockAddrIn,
            std::mem::size_of::<SockAddrIn>() as i32,
            host_buf.as_mut_ptr(),
            host_buf.len() as u32,
            std::ptr::null_mut(),
            0,
            NI_NAMEREQD,
        )
    };
    if rc == 0 {
        let len = host_buf.iter().position(|&b| b == 0).unwrap_or(host_buf.len());
        let name = String::from_utf8_lossy(&host_buf[..len]).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

#[cfg(unix)]
fn native_reverse_dns(ip: Ipv4Addr) -> Option<String> {
    #[cfg(target_os = "macos")]
    #[repr(C)]
    struct SockAddrIn {
        sin_len: u8,
        sin_family: u8,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    #[cfg(not(target_os = "macos"))]
    #[repr(C)]
    struct SockAddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: [u8; 4],
        sin_zero: [u8; 8],
    }

    extern "C" {
        fn getnameinfo(
            sa: *const SockAddrIn,
            salen: u32,
            host: *mut u8,
            hostlen: u32,
            serv: *mut u8,
            servlen: u32,
            flags: i32,
        ) -> i32;
    }

    const NI_NAMEREQD: i32 = 8;

    #[cfg(target_os = "macos")]
    let sa = SockAddrIn {
        sin_len: std::mem::size_of::<SockAddrIn>() as u8,
        sin_family: 2,
        sin_port: 0,
        sin_addr: ip.octets(),
        sin_zero: [0; 8],
    };

    #[cfg(not(target_os = "macos"))]
    let sa = SockAddrIn {
        sin_family: 2,
        sin_port: 0,
        sin_addr: ip.octets(),
        sin_zero: [0; 8],
    };

    let mut host_buf = [0u8; 256];
    let rc = unsafe {
        getnameinfo(
            &sa as *const SockAddrIn,
            std::mem::size_of::<SockAddrIn>() as u32,
            host_buf.as_mut_ptr(),
            host_buf.len() as u32,
            std::ptr::null_mut(),
            0,
            NI_NAMEREQD,
        )
    };
    if rc == 0 {
        let len = host_buf.iter().position(|&b| b == 0).unwrap_or(host_buf.len());
        let name = String::from_utf8_lossy(&host_buf[..len]).trim().to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

// ============================================================================
// Safe external HTTP/HTTPS URL opener
// ============================================================================
pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Solo se permiten enlaces http:// o https://.".to_string());
    }
    if trimmed.contains('"') || trimmed.contains('\n') || trimmed.contains('\r') || trimmed.contains(' ') {
        return Err("URL inválida.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el navegador: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el navegador: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| format!("No se pudo abrir el navegador: {e}"))?;
        Ok(())
    }
}
