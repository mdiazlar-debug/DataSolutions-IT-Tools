use crate::network;
use crate::oui;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

const MAX_PORTS_PER_SCAN: usize = 256;
const PORT_CONCURRENCY: usize = 64;
const CCTV_SWEEP_PORTS: &[u16] = &[554, 8000, 37777, 34567, 8899];
const WEB_CHECK_PORTS: &[u16] = &[80, 443, 8080, 8443];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortScanEntry {
    pub port: u16,
    pub open: bool,
    pub latency_ms: Option<u32>,
    pub service: String,
    pub is_web: bool,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortScanReport {
    pub target: String,
    pub resolved_ip: String,
    pub total_scanned: usize,
    pub open_count: usize,
    pub elapsed_ms: u64,
    pub primary_web_url: Option<String>,
    pub results: Vec<PortScanEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CctvDevice {
    pub ip: String,
    pub ip_num: u32,
    pub mac: String,
    pub brand_model: String,
    pub protocols: Vec<String>, // "ONVIF", "Hikvision", "Dahua", "Puerto"
    pub web_port: u16,
    pub web_url: String,
    pub open_ports: Vec<u16>,
    pub xaddr: String,
}

fn service_label(port: u16) -> (&'static str, bool, bool) {
    match port {
        21 => ("FTP", false, false),
        22 => ("SSH", false, false),
        23 => ("Telnet", false, false),
        53 => ("DNS", false, false),
        80 => ("Web HTTP", true, false),
        81 => ("Web HTTP (Alt)", true, false),
        443 => ("Web HTTPS", true, true),
        445 => ("SMB (Windows)", false, false),
        554 => ("RTSP (Video Cámaras)", false, false),
        3389 => ("RDP (Escritorio Remoto)", false, false),
        5000 => ("UPnP / Synology", true, false),
        5900 => ("VNC", false, false),
        8000 => ("Hikvision SDK / Servicio", false, false),
        8001 => ("Hikvision / Servicio", false, false),
        8080 => ("Web HTTP (Alt)", true, false),
        8081 => ("SonOff / Web Alt", true, false),
        8291 => ("MikroTik WinBox", false, false),
        8443 => ("Web HTTPS (Alt)", true, true),
        8888 => ("Web HTTP (Alt)", true, false),
        8899 => ("ONVIF", false, false),
        9000 => ("NVR / Servicio", false, false),
        34567 => ("XMEye / DVR", false, false),
        37777 => ("Dahua SDK / TCP", false, false),
        37778 => ("Dahua UDP", false, false),
        _ => ("Servicio TCP", false, false),
    }
}

fn build_web_url(host: &str, port: u16, is_https: bool) -> String {
    if is_https {
        if port == 443 {
            format!("https://{host}")
        } else {
            format!("https://{host}:{port}")
        }
    } else if port == 80 {
        format!("http://{host}")
    } else {
        format!("http://{host}:{port}")
    }
}

pub fn parse_ports_spec(spec: &str) -> Result<Vec<u16>, String> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err("Ingresá al menos un puerto para escanear (ej. 80, 443, 554, 8000).".to_string());
    }

    let mut set = BTreeSet::new();
    for token in trimmed.split([',', ';', ' ']) {
        let t = token.trim();
        if t.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = t.split_once('-') {
            let start: u16 = start_s
                .trim()
                .parse()
                .map_err(|_| format!("Puerto inicial inválido en rango: '{t}'"))?;
            let end: u16 = end_s
                .trim()
                .parse()
                .map_err(|_| format!("Puerto final inválido en rango: '{t}'"))?;
            if start == 0 || end == 0 || end < start {
                return Err(format!("Rango de puertos inválido: '{t}'"));
            }
            for p in start..=end {
                set.insert(p);
                if set.len() > MAX_PORTS_PER_SCAN {
                    return Err(format!(
                        "Se superó el máximo de {MAX_PORTS_PER_SCAN} puertos por escaneo."
                    ));
                }
            }
        } else {
            let p: u16 = t
                .parse()
                .map_err(|_| format!("Número de puerto inválido: '{t}'"))?;
            if p == 0 {
                return Err("El puerto 0 no es válido.".to_string());
            }
            set.insert(p);
            if set.len() > MAX_PORTS_PER_SCAN {
                return Err(format!(
                    "Se superó el máximo de {MAX_PORTS_PER_SCAN} puertos por escaneo."
                ));
            }
        }
    }

    if set.is_empty() {
        return Err("No se encontraron puertos válidos para escanear.".to_string());
    }

    Ok(set.into_iter().collect())
}

pub async fn scan_host_ports(target: &str, ports_spec: &str) -> Result<PortScanReport, String> {
    let clean_target = target.trim();
    if clean_target.is_empty() {
        return Err("Ingresá una IP o hostname destino.".to_string());
    }

    let ports = parse_ports_spec(ports_spec)?;

    let resolved_ip: IpAddr = if let Ok(ip) = clean_target.parse::<IpAddr>() {
        ip
    } else {
        let mut addrs = tokio::net::lookup_host((clean_target, 80))
            .await
            .map_err(|_| format!("No se pudo resolver el host '{clean_target}'."))?;
        let mut chosen: Option<IpAddr> = None;
        for addr in addrs.by_ref() {
            if addr.is_ipv4() {
                chosen = Some(addr.ip());
                break;
            }
            if chosen.is_none() {
                chosen = Some(addr.ip());
            }
        }
        chosen.ok_or_else(|| format!("No se encontró dirección IP para '{clean_target}'."))?
    };

    let started = Instant::now();
    let sem = Arc::new(Semaphore::new(PORT_CONCURRENCY));
    let mut handles = Vec::with_capacity(ports.len());
    let host_for_url = resolved_ip.to_string();

    for port in &ports {
        let port = *port;
        let permit = sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| format!("Error de concurrencia: {e}"))?;
        let addr = SocketAddr::new(resolved_ip, port);
        let url_host = host_for_url.clone();

        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let t0 = Instant::now();
            let open = matches!(
                tokio::time::timeout(Duration::from_millis(800), TcpStream::connect(addr)).await,
                Ok(Ok(_))
            );
            let latency_ms = if open {
                Some(t0.elapsed().as_millis().max(1) as u32)
            } else {
                None
            };

            let (svc, is_web, is_https) = service_label(port);
            let web_url = if open && is_web {
                Some(build_web_url(&url_host, port, is_https))
            } else {
                None
            };

            PortScanEntry {
                port,
                open,
                latency_ms,
                service: svc.to_string(),
                is_web,
                web_url,
            }
        }));
    }

    let mut results = Vec::with_capacity(ports.len());
    for h in handles {
        if let Ok(entry) = h.await {
            results.push(entry);
        }
    }
    results.sort_by_key(|r| r.port);

    let open_count = results.iter().filter(|r| r.open).count();

    let preferred_web_order = [80u16, 443, 8080, 8443, 81, 8081, 8888, 5000];
    let mut primary_web_url: Option<String> = None;
    for pref in preferred_web_order {
        if let Some(entry) = results
            .iter()
            .find(|r| r.open && r.port == pref && r.web_url.is_some())
        {
            primary_web_url = entry.web_url.clone();
            break;
        }
    }
    if primary_web_url.is_none() {
        primary_web_url = results
            .iter()
            .find(|r| r.open && r.web_url.is_some())
            .and_then(|r| r.web_url.clone());
    }

    Ok(PortScanReport {
        target: clean_target.to_string(),
        resolved_ip: resolved_ip.to_string(),
        total_scanned: results.len(),
        open_count,
        elapsed_ms: started.elapsed().as_millis() as u64,
        primary_web_url,
        results,
    })
}

// ============================================================================
// MULTI-BRAND CCTV DISCOVERY (ONVIF + Hikvision SADP + Dahua + Subnet Sweep)
// ============================================================================
struct PartialDevice {
    ip: Ipv4Addr,
    mac: String,
    brand_model: String,
    protocol: String,
    web_port: Option<u16>,
    is_https: bool,
    open_ports: Vec<u16>,
    xaddr: String,
}

pub async fn discover_cctv_devices(include_subnet_sweep: bool) -> Result<Vec<CctvDevice>, String> {
    // Gather active physical IPv4 adapters once
    let adapters = tokio::task::spawn_blocking(network::list_adapters)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();

    let mut bind_ips: Vec<Ipv4Addr> = adapters
        .iter()
        .filter_map(|a| a.ip_address.parse::<Ipv4Addr>().ok())
        .collect();
    bind_ips.sort();
    bind_ips.dedup();
    if bind_ips.is_empty() {
        bind_ips.push(Ipv4Addr::UNSPECIFIED);
    }

    let ips_onvif = bind_ips.clone();
    let ips_sadp = bind_ips.clone();
    let ips_dahua = bind_ips.clone();

    let onvif_handle = tokio::task::spawn_blocking(move || discover_onvif(&ips_onvif));
    let sadp_handle = tokio::task::spawn_blocking(move || discover_hikvision_sadp(&ips_sadp));
    let dahua_handle = tokio::task::spawn_blocking(move || discover_dahua(&ips_dahua));

    let sweep_handle = if include_subnet_sweep {
        let sweep_ips = build_local_subnet_targets(&adapters);
        Some(tokio::spawn(async move { sweep_cctv_ports(sweep_ips).await }))
    } else {
        None
    };

    let mut all_partials = Vec::new();
    if let Ok(list) = onvif_handle.await {
        all_partials.extend(list);
    }
    if let Ok(list) = sadp_handle.await {
        all_partials.extend(list);
    }
    if let Ok(list) = dahua_handle.await {
        all_partials.extend(list);
    }
    if let Some(sh) = sweep_handle {
        if let Ok(list) = sh.await {
            all_partials.extend(list);
        }
    }

    // Read ARP table once to backfill MACs for ONVIF/Port-discovered cameras
    let arp_map = tokio::task::spawn_blocking(read_arp_table_simple)
        .await
        .unwrap_or_default();

    // Unify by IP address
    let mut merged: HashMap<Ipv4Addr, CctvDevice> = HashMap::new();
    for p in all_partials {
        let ip_str = p.ip.to_string();
        let entry = merged.entry(p.ip).or_insert_with(|| {
            let port = p.web_port.unwrap_or(80);
            CctvDevice {
                ip: ip_str.clone(),
                ip_num: u32::from(p.ip),
                mac: String::new(),
                brand_model: String::new(),
                protocols: Vec::new(),
                web_port: port,
                web_url: build_web_url(&ip_str, port, p.is_https),
                open_ports: Vec::new(),
                xaddr: String::new(),
            }
        });

        if !entry.protocols.contains(&p.protocol) {
            entry.protocols.push(p.protocol.clone());
        }
        if entry.mac.is_empty() && !p.mac.is_empty() {
            entry.mac = p.mac;
        }
        // Prefer richer brand/model (SADP/Dahua/ONVIF over generic)
        if !p.brand_model.is_empty()
            && (entry.brand_model.is_empty() || entry.brand_model.starts_with("Cámara"))
        {
            entry.brand_model = p.brand_model;
        }
        if let Some(wp) = p.web_port {
            if entry.web_port == 80 || wp != 80 {
                entry.web_port = wp;
                entry.web_url = build_web_url(&ip_str, wp, p.is_https);
            }
        }
        if entry.xaddr.is_empty() && !p.xaddr.is_empty() {
            entry.xaddr = p.xaddr;
        }
        for op in p.open_ports {
            if !entry.open_ports.contains(&op) {
                entry.open_ports.push(op);
            }
        }
    }

    // Backfill MAC from ARP and Brand from OUI dictionary
    let mut devices: Vec<CctvDevice> = merged
        .into_values()
        .map(|mut d| {
            d.open_ports.sort_unstable();
            if d.mac.is_empty() {
                if let Some(m) = arp_map.get(&d.ip) {
                    d.mac = m.clone();
                }
            }
            if d.brand_model.is_empty() || d.brand_model.starts_with("Cámara") {
                if !d.mac.is_empty() {
                    let vendor = oui::lookup_vendor(&d.mac);
                    if !vendor.is_empty() {
                        d.brand_model = vendor;
                    }
                }
            }
            if d.brand_model.is_empty() {
                d.brand_model = infer_brand_from_ports(&d.open_ports);
            }
            d
        })
        .collect();

    devices.sort_by_key(|d| d.ip_num);
    Ok(devices)
}

fn infer_brand_from_ports(ports: &[u16]) -> String {
    if ports.contains(&8000) {
        "Hikvision (Puerto 8000)".to_string()
    } else if ports.contains(&37777) {
        "Dahua (Puerto 37777)".to_string()
    } else if ports.contains(&34567) {
        "XMEye / DVR (Puerto 34567)".to_string()
    } else if ports.contains(&8899) {
        "Cámara ONVIF (Puerto 8899)".to_string()
    } else if ports.contains(&554) {
        "Cámara RTSP (Puerto 554)".to_string()
    } else {
        "Cámara / NVR".to_string()
    }
}

// ============================================================================
// 1) ONVIF WS-Discovery (UDP Multicast 239.255.255.250:3702)
// ============================================================================
fn discover_onvif(bind_ips: &[Ipv4Addr]) -> Vec<PartialDevice> {
    let dest: SocketAddr = "239.255.255.250:3702".parse().unwrap();
    let probes = [
        build_ws_discovery_probe("dn:NetworkVideoTransmitter", "urn:uuid:ds-it-tools-onvif-nvt-1"),
        build_ws_discovery_probe("tds:Device", "urn:uuid:ds-it-tools-onvif-dev-2"),
    ];

    let mut sockets = Vec::new();
    for &bind_ip in bind_ips {
        if let Ok(sock) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(bind_ip), 0)) {
            let _ = sock.set_multicast_ttl_v4(2);
            let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
            for p in &probes {
                let _ = sock.send_to(p.as_bytes(), dest);
            }
            sockets.push(sock);
        }
    }

    let mut results = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(2400);
    let mut buf = [0u8; 8192];

    while Instant::now() < deadline {
        for sock in &sockets {
            while let Ok((len, src)) = sock.recv_from(&mut buf) {
                let xml = String::from_utf8_lossy(&buf[..len]);
                if let Some(dev) = parse_onvif_response(&xml, src.ip()) {
                    results.push(dev);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    results
}

fn build_ws_discovery_probe(probe_type: &str, msg_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope"
            xmlns:w="http://schemas.xmlsoap.org/ws/2004/08/addressing"
            xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery"
            xmlns:dn="http://www.onvif.org/ver10/network/wsdl"
            xmlns:tds="http://www.onvif.org/ver10/device/wsdl">
  <e:Header>
    <w:MessageID>{msg_id}</w:MessageID>
    <w:To e:mustUnderstand="true">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To>
    <w:Action a:mustUnderstand="true" xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action>
  </e:Header>
  <e:Body>
    <d:Probe>
      <d:Types>{probe_type}</d:Types>
    </d:Probe>
  </e:Body>
</e:Envelope>"#
    )
}

fn parse_onvif_response(xml: &str, sender_ip: IpAddr) -> Option<PartialDevice> {
    let xaddrs_raw = extract_xml_tag_content(xml, "XAddrs").unwrap_or_default();
    let scopes_raw = extract_xml_tag_content(xml, "Scopes").unwrap_or_default();

    let xaddr = xaddrs_raw
        .split_whitespace()
        .find(|u| u.starts_with("http://") || u.starts_with("https://"))
        .unwrap_or("")
        .to_string();

    let (ip_str, port, is_https) =
        parse_host_port_from_url(&xaddr).unwrap_or_else(|| (sender_ip.to_string(), 80, false));

    let ip_v4: Ipv4Addr = ip_str
        .parse()
        .ok()
        .or_else(|| match sender_ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })?;

    let mut name_part = String::new();
    let mut hw_part = String::new();
    for scope in scopes_raw.split_whitespace() {
        let lower = scope.to_ascii_lowercase();
        if let Some(idx) = lower.find("/name/") {
            let val = url_decode_basic(&scope[idx + 6..]).trim().to_string();
            if !val.is_empty() && name_part.is_empty() {
                name_part = val;
            }
        } else if let Some(idx) = lower.find("/hardware/") {
            let val = url_decode_basic(&scope[idx + 10..]).trim().to_string();
            if !val.is_empty() && hw_part.is_empty() {
                hw_part = val;
            }
        }
    }

    let brand_model = match (name_part.is_empty(), hw_part.is_empty()) {
        (false, false) if !name_part.eq_ignore_ascii_case(&hw_part) => {
            format!("{name_part} ({hw_part})")
        }
        (false, _) => name_part,
        (true, false) => hw_part,
        (true, true) => "Cámara / NVR ONVIF".to_string(),
    };

    Some(PartialDevice {
        ip: ip_v4,
        mac: String::new(),
        brand_model,
        protocol: "ONVIF".to_string(),
        web_port: Some(port),
        is_https,
        open_ports: Vec::new(),
        xaddr,
    })
}

// ============================================================================
// 2) Hikvision SADP Discovery (UDP 239.255.255.250:37020 — Layer-2 Cross-Subnet)
// ============================================================================
fn discover_hikvision_sadp(bind_ips: &[Ipv4Addr]) -> Vec<PartialDevice> {
    let multicast_ip = Ipv4Addr::new(239, 255, 255, 250);
    let multicast_dest: SocketAddr = SocketAddr::V4(SocketAddrV4::new(multicast_ip, 37020));
    let broadcast_dest: SocketAddr =
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::BROADCAST, 37020));
    let probe = r#"<?xml version="1.0" encoding="utf-8"?><Probe><Uuid>DS-IT-TOOLS-SADP-1400</Uuid><Types>inquiry</Types></Probe>"#;

    let mut listen_sockets: Vec<UdpSocket> = Vec::new();

    // 1) Primary multicast listener bound to 0.0.0.0:37020 with SO_REUSEADDR
    //    (falls back to ephemeral port 0 if 37020 is exclusively occupied).
    //    Hikvision cameras on different subnets (e.g. 192.0.0.64) reply back via
    //    multicast to 239.255.255.250:37020, so joining the group on every active
    //    physical NIC is essential for cross-subnet Layer-2 discovery.
    if let Ok(s2) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
        let _ = s2.set_reuse_address(true);
        let _ = s2.set_broadcast(true);
        let _ = s2.set_multicast_ttl_v4(4);
        let _ = s2.set_multicast_loop_v4(false);

        let bind_37020 = SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 37020));
        let bound = s2.bind(&bind_37020).is_ok()
            || s2
                .bind(&SockAddr::from(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))
                .is_ok();

        if bound {
            for &iface_ip in bind_ips {
                let _ = s2.join_multicast_v4(&multicast_ip, &iface_ip);
            }
            let udp: UdpSocket = s2.into();
            let _ = udp.set_read_timeout(Some(Duration::from_millis(100)));

            // Send multicast probe out of each physical interface from port 37020
            for &iface_ip in bind_ips {
                if !iface_ip.is_unspecified() {
                    let s2_ref = socket2::SockRef::from(&udp);
                    let _ = s2_ref.set_multicast_if_v4(&iface_ip);
                }
                let _ = udp.send_to(probe.as_bytes(), multicast_dest);
            }
            listen_sockets.push(udp);
        }
    }

    // 2) Per-interface sockets for directed broadcast (255.255.255.255:37020) and
    //    multicast on each active physical NIC (handles unicast replies & multi-NIC routing).
    for &iface_ip in bind_ips {
        if let Ok(s2) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
            let _ = s2.set_reuse_address(true);
            let _ = s2.set_broadcast(true);
            let _ = s2.set_multicast_ttl_v4(4);
            let _ = s2.set_multicast_loop_v4(false);
            if !iface_ip.is_unspecified() {
                let _ = s2.set_multicast_if_v4(&iface_ip);
            }
            if s2
                .bind(&SockAddr::from(SocketAddrV4::new(iface_ip, 0)))
                .is_ok()
            {
                let udp: UdpSocket = s2.into();
                let _ = udp.set_read_timeout(Some(Duration::from_millis(80)));
                let _ = udp.send_to(probe.as_bytes(), multicast_dest);
                let _ = udp.send_to(probe.as_bytes(), broadcast_dest);
                listen_sockets.push(udp);
            }
        }
    }

    let mut results = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(2500);
    let mut buf = [0u8; 8192];

    while Instant::now() < deadline {
        for sock in &listen_sockets {
            while let Ok((len, src)) = sock.recv_from(&mut buf) {
                let xml = String::from_utf8_lossy(&buf[..len]);
                if let Some(dev) = parse_sadp_response(&xml, src.ip()) {
                    results.push(dev);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    results
}

fn parse_sadp_response(xml: &str, sender_ip: IpAddr) -> Option<PartialDevice> {
    if !xml.to_ascii_lowercase().contains("probematch") {
        return None;
    }

    let ipv4_str = extract_xml_tag_content(xml, "IPv4Address").unwrap_or_default();
    let ip: Ipv4Addr = ipv4_str
        .parse()
        .ok()
        .or_else(|| match sender_ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })?;

    let mac_raw = extract_xml_tag_content(xml, "MAC").unwrap_or_default();
    let mac = normalize_mac_simple(&mac_raw).unwrap_or_default();

    let desc = extract_xml_tag_content(xml, "DeviceDescription").unwrap_or_default();
    let brand_model = if desc.is_empty() {
        "Hikvision (SADP)".to_string()
    } else if desc.to_ascii_lowercase().contains("hikvision") {
        desc
    } else {
        format!("Hikvision {desc}")
    };

    let http_port = extract_xml_tag_content(xml, "HttpPort")
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(80);
    let cmd_port = extract_xml_tag_content(xml, "CommandPort")
        .and_then(|s| s.parse::<u16>().ok())
        .filter(|&p| p > 0);

    let mut open_ports = vec![http_port];
    if let Some(cp) = cmd_port {
        if !open_ports.contains(&cp) {
            open_ports.push(cp);
        }
    }

    Some(PartialDevice {
        ip,
        mac,
        brand_model,
        protocol: "Hikvision".to_string(),
        web_port: Some(http_port),
        is_https: http_port == 443 || http_port == 8443,
        open_ports,
        xaddr: String::new(),
    })
}

// ============================================================================
// 3) Dahua Discovery (ConfigTool / DHIP UDP 37810)
// ============================================================================
fn discover_dahua(bind_ips: &[Ipv4Addr]) -> Vec<PartialDevice> {
    let broadcast_dest: SocketAddr = "255.255.255.255:37810".parse().unwrap();
    let multicast_dest: SocketAddr = "239.255.255.255:37810".parse().unwrap();

    // Standard DHIP v2 discovery packet (32-byte binary header + JSON payload)
    let json_body = br#"{"method":"DHDiscover.search","params":{"mac":"","uni":1}}"#;
    let body_len = json_body.len() as u32;
    let mut pkt = vec![0u8; 32 + json_body.len()];
    pkt[0] = 0x20; // Packet length prefix / magic
    pkt[4..8].copy_from_slice(b"DHIP");
    pkt[16..20].copy_from_slice(&body_len.to_le_bytes());
    pkt[24..28].copy_from_slice(&body_len.to_le_bytes());
    pkt[32..].copy_from_slice(json_body);

    let mut sockets = Vec::new();
    for &bind_ip in bind_ips {
        if let Ok(sock) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(bind_ip), 0)) {
            let _ = sock.set_broadcast(true);
            let _ = sock.set_multicast_ttl_v4(2);
            let _ = sock.set_read_timeout(Some(Duration::from_millis(100)));
            let _ = sock.send_to(&pkt, broadcast_dest);
            let _ = sock.send_to(&pkt, multicast_dest);
            sockets.push(sock);
        }
    }

    let mut results = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(2400);
    let mut buf = [0u8; 8192];

    while Instant::now() < deadline {
        for sock in &sockets {
            while let Ok((len, src)) = sock.recv_from(&mut buf) {
                if let Some(dev) = parse_dahua_response(&buf[..len], src.ip()) {
                    results.push(dev);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    results
}

fn parse_dahua_response(data: &[u8], sender_ip: IpAddr) -> Option<PartialDevice> {
    let text = String::from_utf8_lossy(data);
    let json_start = text.find('{')?;
    let json_end = text.rfind('}')?;
    if json_end <= json_start {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(&text[json_start..=json_end]).ok()?;
    let info = val
        .get("params")
        .and_then(|p| p.get("deviceInfo"))
        .or_else(|| val.get("params"))?;

    let ip_str = info
        .get("IPv4Address")
        .and_then(|v| v.get("IPAddress"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let ip: Ipv4Addr = ip_str
        .parse()
        .ok()
        .or_else(|| match sender_ip {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        })?;

    let mac_raw = val
        .get("mac")
        .or_else(|| info.get("mac"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let mac = normalize_mac_simple(mac_raw).unwrap_or_default();

    let vendor = info
        .get("Vendor")
        .and_then(|v| v.as_str())
        .unwrap_or("Dahua");
    let dev_type = info
        .get("DeviceType")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let brand_model = if dev_type.is_empty() {
        format!("{vendor} (Dahua)")
    } else if dev_type.to_ascii_lowercase().contains(&vendor.to_ascii_lowercase()) {
        dev_type.to_string()
    } else {
        format!("{vendor} {dev_type}")
    };

    let http_port = info
        .get("HttpPort")
        .and_then(|v| v.as_u64())
        .map(|p| p as u16)
        .filter(|&p| p > 0)
        .unwrap_or(80);

    Some(PartialDevice {
        ip,
        mac,
        brand_model,
        protocol: "Dahua".to_string(),
        web_port: Some(http_port),
        is_https: http_port == 443 || http_port == 8443,
        open_ports: vec![http_port, 37777],
        xaddr: String::new(),
    })
}

// ============================================================================
// 4) Fast Local Subnet CCTV Port Sweep (554, 8000, 37777, 34567, 8899)
// ============================================================================
fn build_local_subnet_targets(adapters: &[network::NetworkAdapter]) -> Vec<Ipv4Addr> {
    let Some(primary) = adapters
        .iter()
        .find(|a| a.ip_address.parse::<Ipv4Addr>().is_ok())
    else {
        return Vec::new();
    };
    let Ok(ip) = primary.ip_address.parse::<Ipv4Addr>() else {
        return Vec::new();
    };
    let o = ip.octets();
    (1u8..=254u8)
        .map(|last| Ipv4Addr::new(o[0], o[1], o[2], last))
        .collect()
}

async fn sweep_cctv_ports(targets: Vec<Ipv4Addr>) -> Vec<PartialDevice> {
    if targets.is_empty() {
        return Vec::new();
    }

    let sem = Arc::new(Semaphore::new(64));
    let mut handles = Vec::with_capacity(targets.len());

    for ip in targets {
        let Ok(permit) = sem.clone().acquire_owned().await else {
            break;
        };
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let mut open_cctv = Vec::new();
            let mut join_set = tokio::task::JoinSet::new();
            for &port in CCTV_SWEEP_PORTS {
                let addr = SocketAddr::new(IpAddr::V4(ip), port);
                join_set.spawn(async move {
                    if matches!(
                        tokio::time::timeout(Duration::from_millis(300), TcpStream::connect(addr)).await,
                        Ok(Ok(_))
                    ) {
                        Some(port)
                    } else {
                        None
                    }
                });
            }
            while let Some(res) = join_set.join_next().await {
                if let Ok(Some(p)) = res {
                    open_cctv.push(p);
                }
            }

            if open_cctv.is_empty() {
                return None;
            }

            // Host has at least one CCTV port open -> quickly check web ports
            let mut web_port: Option<u16> = None;
            let mut is_https = false;
            for &wp in WEB_CHECK_PORTS {
                let addr = SocketAddr::new(IpAddr::V4(ip), wp);
                if matches!(
                    tokio::time::timeout(Duration::from_millis(280), TcpStream::connect(addr)).await,
                    Ok(Ok(_))
                ) {
                    open_cctv.push(wp);
                    if web_port.is_none() {
                        web_port = Some(wp);
                        is_https = wp == 443 || wp == 8443;
                    }
                }
            }
            open_cctv.sort_unstable();

            Some(PartialDevice {
                ip,
                mac: String::new(),
                brand_model: String::new(),
                protocol: "Puerto".to_string(),
                web_port,
                is_https,
                open_ports: open_cctv,
                xaddr: String::new(),
            })
        }));
    }

    let mut found = Vec::new();
    for h in handles {
        if let Ok(Some(dev)) = h.await {
            found.push(dev);
        }
    }
    found
}

// ============================================================================
// XML / URL / MAC / ARP Helpers
// ============================================================================
fn extract_xml_tag_content(xml: &str, tag_suffix: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let suffix_lower = tag_suffix.to_ascii_lowercase();
    let mut search_from = 0;

    while let Some(lt) = lower[search_from..].find('<') {
        let tag_start = search_from + lt;
        let Some(gt_rel) = lower[tag_start..].find('>') else {
            break;
        };
        let tag_end = tag_start + gt_rel;
        let tag_inner = lower[tag_start + 1..tag_end].trim();

        if !tag_inner.starts_with('/') && !tag_inner.starts_with('!') && !tag_inner.starts_with('?') {
            let tag_name = tag_inner.split_whitespace().next().unwrap_or("");
            let matches_name =
                tag_name == suffix_lower || tag_name.ends_with(&format!(":{suffix_lower}"));
            if matches_name {
                let content_start = tag_end + 1;
                let close_needle = format!("</{tag_name}>");
                if let Some(close_rel) = lower[content_start..].find(&close_needle) {
                    return Some(xml[content_start..content_start + close_rel].trim().to_string());
                }
            }
        }
        search_from = tag_end + 1;
    }
    None
}

fn url_decode_basic(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn parse_host_port_from_url(url: &str) -> Option<(String, u16, bool)> {
    let (is_https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return None;
    };

    let authority = rest.split('/').next()?;
    if authority.starts_with('[') {
        return None;
    }
    if let Some((host, port_s)) = authority.split_once(':') {
        let port = port_s.parse::<u16>().unwrap_or(if is_https { 443 } else { 80 });
        Some((host.to_string(), port, is_https))
    } else {
        Some((authority.to_string(), if is_https { 443 } else { 80 }, is_https))
    }
}

fn normalize_mac_simple(raw: &str) -> Option<String> {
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
    if bytes.iter().all(|&b| b == 0) || bytes.iter().all(|&b| b == 0xFF) || (bytes[0] & 0x01) != 0 {
        return None;
    }
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    ))
}

fn read_arp_table_simple() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut cmd = std::process::Command::new("arp");
    cmd.arg("-a");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    if let Ok(out) = cmd.output() {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let mut found_ip = None;
            let mut found_mac = None;
            for tok in line.split_whitespace() {
                let t = tok.trim_matches(|c| c == '(' || c == ')');
                if found_ip.is_none() && t.parse::<Ipv4Addr>().is_ok() {
                    found_ip = Some(t.to_string());
                } else if found_mac.is_none() && (t.contains('-') || t.contains(':')) {
                    if let Some(m) = normalize_mac_simple(t) {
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
