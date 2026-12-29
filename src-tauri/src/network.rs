use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapter {
    pub id: String,
    pub display_name: String,
    pub device_name: String,
    pub adapter_type: String, // "ethernet" | "wifi"
    pub status: String,
    pub is_dhcp: bool,
    pub ip_address: String,
    pub subnet_mask: String,
    pub gateway: String,
    pub dns_servers: Vec<String>,
    pub mac_address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyNetworkRequest {
    pub adapter_id: String,
    pub mode: String, // "dhcp" | "static"
    pub ip_address: Option<String>,
    pub subnet_mask: Option<String>,
    pub gateway: Option<String>,
    pub dns_primary: Option<String>,
    pub dns_secondary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyNetworkResponse {
    pub success: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicIpInfo {
    pub ip: Option<String>,
    pub provider: Option<String>,
    pub error: Option<String>,
}

/// Validates an IPv4 address string.
pub fn validate_ipv4(value: &str, field_name: &str) -> Result<Ipv4Addr, String> {
    let trimmed = value.trim();
    trimmed
        .parse::<Ipv4Addr>()
        .map_err(|_| format!("{field_name} no es una dirección IPv4 válida: '{trimmed}'"))
}

/// Validates a contiguous IPv4 subnet mask and returns (Ipv4Addr, prefix_length).
pub fn validate_subnet_mask(value: &str) -> Result<(Ipv4Addr, u8), String> {
    let addr = validate_ipv4(value, "Máscara de subred")?;
    let bits = u32::from(addr);
    if bits == 0 || bits == u32::MAX {
        return Err(format!("Máscara de subred fuera de rango: '{value}'"));
    }
    let inverted = !bits;
    if (inverted & (inverted.wrapping_add(1))) != 0 {
        return Err(format!(
            "Máscara de subred inválida (los bits no son contiguos): '{value}'"
        ));
    }
    Ok((addr, bits.count_ones() as u8))
}

/// Converts a CIDR prefix length (0..=32) to a dotted IPv4 subnet mask.
#[allow(dead_code)]
pub fn prefix_to_mask(prefix: u8) -> String {
    if prefix == 0 {
        return "0.0.0.0".to_string();
    }
    let mask = if prefix >= 32 {
        u32::MAX
    } else {
        !0u32 << (32 - prefix)
    };
    Ipv4Addr::from(mask).to_string()
}

/// Returns true if an adapter name or description looks virtual or non-physical.
#[allow(dead_code)]
pub fn is_virtual_adapter(name: &str, desc: &str) -> bool {
    let combined = format!("{} {}", name.to_lowercase(), desc.to_lowercase());
    const EXCLUDED: &[&str] = &[
        "loopback",
        "vethernet",
        "hyper-v",
        "virtualbox",
        "vmware",
        "docker",
        "wsl",
        "bluetooth",
        "tap-windows",
        "wintun",
        "wireguard",
        "tailscale",
        "zerotier",
        "hamachi",
        "radmin",
        "npcap",
        "wan miniport",
        "teredo",
        "isatap",
        "6to4",
        "virtual",
        "veth",
        "br-",
        "virbr",
        "utun",
        "awdl",
        "llw",
    ];
    EXCLUDED.iter().any(|kw| combined.contains(kw))
}

struct ValidatedConfig {
    adapter_id: String,
    is_dhcp: bool,
    ip: Option<String>,
    mask: Option<String>,
    #[allow(dead_code)]
    prefix: Option<u8>,
    gateway: Option<String>,
    dns_primary: Option<String>,
    dns_secondary: Option<String>,
}

fn validate_request(req: &ApplyNetworkRequest) -> Result<ValidatedConfig, String> {
    let adapter_id = req.adapter_id.trim().to_string();
    if adapter_id.is_empty() {
        return Err("Seleccioná un adaptador de red válido.".to_string());
    }
    if adapter_id.contains('\n') || adapter_id.contains('\r') || adapter_id.contains('\0') {
        return Err("Nombre de adaptador inválido.".to_string());
    }

    let mode = req.mode.trim().to_lowercase();
    if mode == "dhcp" {
        return Ok(ValidatedConfig {
            adapter_id,
            is_dhcp: true,
            ip: None,
            mask: None,
            prefix: None,
            gateway: None,
            dns_primary: None,
            dns_secondary: None,
        });
    }

    if mode != "static" {
        return Err(format!("Modo de configuración no soportado: '{}'", req.mode));
    }

    let ip_raw = req
        .ip_address
        .as_deref()
        .ok_or_else(|| "Ingresá una dirección IP fija.".to_string())?;
    let ip = validate_ipv4(ip_raw, "Dirección IP")?.to_string();

    let mask_raw = req.subnet_mask.as_deref().unwrap_or("255.255.255.0");
    let (mask_addr, prefix) = validate_subnet_mask(mask_raw)?;

    let gateway = match req.gateway.as_deref().map(str::trim) {
        Some(g) if !g.is_empty() => Some(validate_ipv4(g, "Gateway")?.to_string()),
        _ => None,
    };

    let dns_primary = match req.dns_primary.as_deref().map(str::trim) {
        Some(d) if !d.is_empty() => Some(validate_ipv4(d, "DNS primario")?.to_string()),
        _ => None,
    };

    let dns_secondary = match req.dns_secondary.as_deref().map(str::trim) {
        Some(d) if !d.is_empty() => {
            if dns_primary.is_none() {
                return Err("Para usar un DNS secundario, primero completá el DNS primario.".to_string());
            }
            Some(validate_ipv4(d, "DNS secundario")?.to_string())
        }
        _ => None,
    };

    Ok(ValidatedConfig {
        adapter_id,
        is_dhcp: false,
        ip: Some(ip),
        mask: Some(mask_addr.to_string()),
        prefix: Some(prefix),
        gateway,
        dns_primary,
        dns_secondary,
    })
}

pub async fn fetch_public_ip() -> PublicIpInfo {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .user_agent("DataSolutions-IT-Tools/1.0.0")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return PublicIpInfo {
                ip: None,
                provider: None,
                error: Some(format!("Error HTTP: {e}")),
            }
        }
    };

    let endpoints = [
        ("ipify", "https://api.ipify.org"),
        ("icanhazip", "https://ipv4.icanhazip.com"),
        ("ifconfig", "https://ifconfig.me/ip"),
    ];

    for (provider, url) in endpoints {
        if let Ok(resp) = client.get(url).send().await {
            if resp.status().is_success() {
                if let Ok(text) = resp.text().await {
                    let candidate = text.trim();
                    if candidate.parse::<IpAddr>().is_ok() {
                        return PublicIpInfo {
                            ip: Some(candidate.to_string()),
                            provider: Some(provider.to_string()),
                            error: None,
                        };
                    }
                }
            }
        }
    }

    PublicIpInfo {
        ip: None,
        provider: None,
        error: Some("Sin acceso a Internet".to_string()),
    }
}

pub fn list_adapters() -> Result<Vec<NetworkAdapter>, String> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::list_adapters()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::list_adapters()
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::list_adapters()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Err("Sistema operativo no soportado.".to_string())
    }
}

pub fn apply_config(req: &ApplyNetworkRequest) -> Result<ApplyNetworkResponse, String> {
    let cfg = validate_request(req)?;
    #[cfg(target_os = "windows")]
    {
        windows_impl::apply_config(&cfg)
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::apply_config(&cfg)
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::apply_config(&cfg)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        let _ = cfg;
        Err("Sistema operativo no soportado.".to_string())
    }
}

// ============================================================================
// WINDOWS IMPLEMENTATION
// ============================================================================
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;
    use std::fs;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    #[derive(Debug, Deserialize)]
    struct PsAdapter {
        name: String,
        description: String,
        mac: Option<String>,
        media_type: Option<String>,
        is_virtual: Option<bool>,
        is_dhcp: Option<bool>,
        ip: Option<String>,
        prefix: Option<u8>,
        gateway: Option<String>,
        dns: Option<Vec<String>>,
    }

    fn ps_escape(s: &str) -> String {
        s.replace('\'', "''")
    }

    pub fn list_adapters() -> Result<Vec<NetworkAdapter>, String> {
        let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$OutputEncoding = [System.Text.Encoding]::UTF8
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$adapters = Get-NetAdapter | Where-Object { $_.Status -eq 'Up' }
$results = @()

foreach ($a in $adapters) {
    $idx = $a.ifIndex
    $ipIf = Get-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv4 | Select-Object -First 1
    $ipObj = Get-NetIPAddress -InterfaceIndex $idx -AddressFamily IPv4 | Where-Object { $_.IPAddress -notlike '127.*' } | Select-Object -First 1
    $cfg = Get-NetIPConfiguration -InterfaceIndex $idx
    $gw = $null
    if ($cfg -and $cfg.IPv4DefaultGateway) {
        $gw = ($cfg.IPv4DefaultGateway | Select-Object -First 1).NextHop
    }
    $dnsList = @()
    if ($cfg -and $cfg.DNSServer) {
        $dnsEntry = $cfg.DNSServer | Where-Object { $_.AddressFamily -eq 2 } | Select-Object -First 1
        if ($dnsEntry -and $dnsEntry.ServerAddresses) {
            $dnsList = @($dnsEntry.ServerAddresses | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' })
        }
    }

    $results += [PSCustomObject]@{
        name        = [string]$a.Name
        description = [string]$a.InterfaceDescription
        mac         = [string]$a.MacAddress
        media_type  = [string]$a.PhysicalMediaType
        is_virtual  = [bool]$a.Virtual
        is_dhcp     = ($ipIf -and $ipIf.Dhcp -eq 'Enabled')
        ip          = if ($ipObj) { [string]$ipObj.IPAddress } else { '' }
        prefix      = if ($ipObj) { [int]$ipObj.PrefixLength } else { 24 }
        gateway     = if ($gw) { [string]$gw } else { '' }
        dns         = @($dnsList)
    }
}

if ($results.Count -eq 0) {
    Write-Output '[]'
} else {
    $json = ConvertTo-Json -InputObject @($results) -Depth 4 -Compress
    Write-Output $json
}
"#;

        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("No se pudo ejecutar PowerShell para leer adaptadores: {e}"))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Error al consultar adaptadores de red: {stderr}"));
        }

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if stdout.is_empty() || stdout == "[]" {
            return Ok(Vec::new());
        }

        let parsed: Vec<PsAdapter> = serde_json::from_str(&stdout)
            .map_err(|e| format!("Error al interpretar la lista de adaptadores: {e}"))?;

        let mut adapters: Vec<NetworkAdapter> = parsed
            .into_iter()
            .filter(|a| {
                if a.is_virtual.unwrap_or(false) {
                    return false;
                }
                !is_virtual_adapter(&a.name, &a.description)
            })
            .map(|a| {
                let media_lower = format!(
                    "{} {} {}",
                    a.media_type.unwrap_or_default().to_lowercase(),
                    a.name.to_lowercase(),
                    a.description.to_lowercase()
                );
                let adapter_type = if media_lower.contains("802.11")
                    || media_lower.contains("wireless")
                    || media_lower.contains("wi-fi")
                    || media_lower.contains("wifi")
                    || media_lower.contains("wlan")
                {
                    "wifi".to_string()
                } else {
                    "ethernet".to_string()
                };

                let ip_address = a.ip.unwrap_or_default();
                let subnet_mask = if ip_address.is_empty() {
                    "255.255.255.0".to_string()
                } else {
                    prefix_to_mask(a.prefix.unwrap_or(24))
                };

                NetworkAdapter {
                    id: a.name.clone(),
                    display_name: a.name,
                    device_name: a.description,
                    adapter_type,
                    status: "connected".to_string(),
                    is_dhcp: a.is_dhcp.unwrap_or(true),
                    ip_address,
                    subnet_mask,
                    gateway: a.gateway.unwrap_or_default(),
                    dns_servers: a.dns.unwrap_or_default(),
                    mac_address: a.mac.unwrap_or_default(),
                }
            })
            .collect();

        // Sort: adapters with gateway first, then ethernet before wifi, then alphabetical.
        adapters.sort_by(|a, b| {
            let a_gw = !a.gateway.is_empty();
            let b_gw = !b.gateway.is_empty();
            b_gw.cmp(&a_gw)
                .then_with(|| a.adapter_type.cmp(&b.adapter_type))
                .then_with(|| a.display_name.cmp(&b.display_name))
        });

        Ok(adapters)
    }

    pub fn apply_config(cfg: &ValidatedConfig) -> Result<ApplyNetworkResponse, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let pid = std::process::id();
        let temp_dir = std::env::temp_dir();
        let script_path = temp_dir.join(format!("ds_net_apply_{pid}_{ts}.ps1"));
        let log_path = temp_dir.join(format!("ds_net_log_{pid}_{ts}.txt"));

        let adapter_ps = ps_escape(&cfg.adapter_id);
        let log_ps = ps_escape(&log_path.to_string_lossy());

        let mut lines = vec![
            "$ErrorActionPreference = 'Continue'".to_string(),
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8".to_string(),
            format!("$logFile = '{log_ps}'"),
            format!("$adapter = '{adapter_ps}'"),
            "$logs = @()".to_string(),
            "$failed = $false".to_string(),
            r#"function Run-Netsh([string[]]$netshArgs) {
    $out = (& netsh.exe @netshArgs 2>&1 | Out-String).Trim()
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        if ($out -match 'DHCP.*(already enabled|ya est)' -or $out -match 'ya est.*habilitado') {
            $script:logs += "OK (DHCP ya habilitado)"
            return
        }
        $script:failed = $true
        $script:logs += "ERROR ($code): $out"
    } elseif ($out) {
        $script:logs += $out
    }
}"#
            .to_string(),
        ];

        if cfg.is_dhcp {
            lines.push(
                "Run-Netsh @('interface', 'ipv4', 'set', 'address', \"name=$adapter\", 'source=dhcp')"
                    .to_string(),
            );
            lines.push(
                "Run-Netsh @('interface', 'ipv4', 'set', 'dnsservers', \"name=$adapter\", 'source=dhcp')"
                    .to_string(),
            );
        } else {
            let ip = cfg.ip.as_deref().unwrap_or("");
            let mask = cfg.mask.as_deref().unwrap_or("255.255.255.0");
            if let Some(gw) = cfg.gateway.as_deref() {
                lines.push(format!(
                    "Run-Netsh @('interface', 'ipv4', 'set', 'address', \"name=$adapter\", 'source=static', 'addr={ip}', 'mask={mask}', 'gateway={gw}', 'gwmetric=1')"
                ));
            } else {
                lines.push(format!(
                    "Run-Netsh @('interface', 'ipv4', 'set', 'address', \"name=$adapter\", 'source=static', 'addr={ip}', 'mask={mask}', 'gateway=none')"
                ));
            }

            if let Some(dns1) = cfg.dns_primary.as_deref() {
                lines.push(format!(
                    "Run-Netsh @('interface', 'ipv4', 'set', 'dnsservers', \"name=$adapter\", 'source=static', 'address={dns1}', 'primary', 'validate=no')"
                ));
                if let Some(dns2) = cfg.dns_secondary.as_deref() {
                    lines.push(format!(
                        "Run-Netsh @('interface', 'ipv4', 'add', 'dnsservers', \"name=$adapter\", 'address={dns2}', 'index=2', 'validate=no')"
                    ));
                }
            } else {
                lines.push(
                    "Run-Netsh @('interface', 'ipv4', 'set', 'dnsservers', \"name=$adapter\", 'source=dhcp')"
                        .to_string(),
                );
            }
        }

        lines.push("Set-Content -Path $logFile -Value ($logs -join \"`n\") -Encoding UTF8".to_string());
        lines.push("if ($failed) { exit 1 } else { exit 0 }".to_string());

        let ps_content = lines.join("\r\n");
        fs::write(&script_path, ps_content)
            .map_err(|e| format!("No se pudo preparar el script temporal: {e}"))?;

        let script_path_ps = ps_escape(&script_path.to_string_lossy());
        let launcher = format!(
            "$ErrorActionPreference = 'Stop'; \
             try {{ \
                 $p = Start-Process -FilePath 'powershell.exe' \
                     -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File','{script_path_ps}') \
                     -Verb RunAs -PassThru -Wait; \
                 exit $p.ExitCode \
             }} catch {{ \
                 [Console]::Error.WriteLine($_.Exception.Message); \
                 exit 1223 \
             }}"
        );

        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &launcher])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        let log_text = fs::read_to_string(&log_path).unwrap_or_default().trim().to_string();
        let _ = fs::remove_file(&script_path);
        let _ = fs::remove_file(&log_path);

        let output = output.map_err(|e| format!("No se pudo iniciar la elevación UAC: {e}"))?;

        if output.status.success() {
            let summary = if cfg.is_dhcp {
                format!("DHCP aplicado correctamente en '{}'.", cfg.adapter_id)
            } else {
                format!(
                    "IP fija {} aplicada correctamente en '{}'.",
                    cfg.ip.as_deref().unwrap_or(""),
                    cfg.adapter_id
                )
            };
            return Ok(ApplyNetworkResponse {
                success: true,
                message: summary,
            });
        }

        let code = output.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if code == 1223
            || stderr.to_lowercase().contains("cancel")
            || stderr.to_lowercase().contains("canceled")
        {
            return Err(
                "Operación cancelada: se requieren permisos de administrador (UAC) para modificar la red."
                    .to_string(),
            );
        }

        let detail = if !log_text.is_empty() {
            log_text
        } else if !stderr.is_empty() {
            stderr
        } else {
            format!("Código de salida {code}")
        };

        Err(format!("No se pudo aplicar la configuración de red: {detail}"))
    }
}

// ============================================================================
// LINUX IMPLEMENTATION (nmcli + pkexec)
// ============================================================================
#[cfg(target_os = "linux")]
mod linux_impl {
    use super::*;
    use std::process::Command;

    fn sh_escape(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    pub fn list_adapters() -> Result<Vec<NetworkAdapter>, String> {
        let status_out = Command::new("nmcli")
            .args(["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"])
            .output()
            .map_err(|e| format!("No se pudo ejecutar nmcli (verificá NetworkManager): {e}"))?;

        if !status_out.status.success() {
            return Err(format!(
                "Error al consultar nmcli: {}",
                String::from_utf8_lossy(&status_out.stderr)
            ));
        }

        let stdout = String::from_utf8_lossy(&status_out.stdout);
        let mut adapters = Vec::new();

        for line in stdout.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() < 4 {
                continue;
            }
            let device = parts[0].trim();
            let dev_type = parts[1].trim();
            let state = parts[2].trim();
            let conn = parts[3..].join(":").trim().to_string();

            if (dev_type != "ethernet" && dev_type != "wifi") || state != "connected" {
                continue;
            }
            if is_virtual_adapter(device, &conn) {
                continue;
            }

            let detail_out = Command::new("nmcli")
                .args([
                    "-t",
                    "-f",
                    "IP4.ADDRESS,IP4.GATEWAY,IP4.DNS,GENERAL.HWADDR",
                    "device",
                    "show",
                    device,
                ])
                .output();

            let mut ip_address = String::new();
            let mut subnet_mask = "255.255.255.0".to_string();
            let mut gateway = String::new();
            let mut dns_servers = Vec::new();
            let mut mac_address = String::new();

            if let Ok(d) = detail_out {
                for dl in String::from_utf8_lossy(&d.stdout).lines() {
                    if let Some((k, v)) = dl.split_once(':') {
                        let val = v.trim();
                        if k.starts_with("IP4.ADDRESS") && ip_address.is_empty() {
                            if let Some((ip_part, pref_part)) = val.split_once('/') {
                                ip_address = ip_part.to_string();
                                if let Ok(p) = pref_part.parse::<u8>() {
                                    subnet_mask = prefix_to_mask(p);
                                }
                            }
                        } else if k == "IP4.GATEWAY" && val != "--" {
                            gateway = val.to_string();
                        } else if k.starts_with("IP4.DNS") && !val.is_empty() {
                            dns_servers.push(val.to_string());
                        } else if k == "GENERAL.HWADDR" {
                            mac_address = val.to_string();
                        }
                    }
                }
            }

            let is_dhcp = if !conn.is_empty() {
                Command::new("nmcli")
                    .args(["-g", "ipv4.method", "connection", "show", &conn])
                    .output()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim() != "manual")
                    .unwrap_or(true)
            } else {
                true
            };

            adapters.push(NetworkAdapter {
                id: if conn.is_empty() {
                    device.to_string()
                } else {
                    conn.clone()
                },
                display_name: if conn.is_empty() {
                    device.to_string()
                } else {
                    format!("{conn} ({device})")
                },
                device_name: device.to_string(),
                adapter_type: dev_type.to_string(),
                status: "connected".to_string(),
                is_dhcp,
                ip_address,
                subnet_mask,
                gateway,
                dns_servers,
                mac_address,
            });
        }

        Ok(adapters)
    }

    pub fn apply_config(cfg: &ValidatedConfig) -> Result<ApplyNetworkResponse, String> {
        let conn = sh_escape(&cfg.adapter_id);
        let cmd_str = if cfg.is_dhcp {
            format!(
                "nmcli connection modify {conn} ipv4.method auto ipv4.addresses '' ipv4.gateway '' ipv4.dns '' && nmcli connection up {conn}"
            )
        } else {
            let ip = cfg.ip.as_deref().unwrap_or("");
            let prefix = cfg.prefix.unwrap_or(24);
            let cidr = sh_escape(&format!("{ip}/{prefix}"));
            let gw = sh_escape(cfg.gateway.as_deref().unwrap_or(""));
            let mut dns_parts = Vec::new();
            if let Some(d1) = cfg.dns_primary.as_deref() {
                dns_parts.push(d1);
            }
            if let Some(d2) = cfg.dns_secondary.as_deref() {
                dns_parts.push(d2);
            }
            let dns = sh_escape(&dns_parts.join(" "));
            format!(
                "nmcli connection modify {conn} ipv4.method manual ipv4.addresses {cidr} ipv4.gateway {gw} ipv4.dns {dns} && nmcli connection up {conn}"
            )
        };

        let output = Command::new("pkexec")
            .args(["sh", "-c", &cmd_str])
            .output()
            .map_err(|e| format!("No se pudo ejecutar pkexec: {e}"))?;

        if output.status.success() {
            let msg = if cfg.is_dhcp {
                format!("DHCP aplicado correctamente en '{}'.", cfg.adapter_id)
            } else {
                format!(
                    "IP fija {} aplicada correctamente en '{}'.",
                    cfg.ip.as_deref().unwrap_or(""),
                    cfg.adapter_id
                )
            };
            return Ok(ApplyNetworkResponse {
                success: true,
                message: msg,
            });
        }

        let code = output.status.code().unwrap_or(-1);
        if code == 126 || code == 127 {
            return Err("Operación cancelada o sin permisos de administrador (pkexec).".to_string());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(format!("Error al aplicar configuración con nmcli: {stderr}"))
    }
}

// ============================================================================
// MACOS IMPLEMENTATION (networksetup + osascript)
// ============================================================================
#[cfg(target_os = "macos")]
mod macos_impl {
    use super::*;
    use std::process::Command;

    fn sh_escape(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    pub fn list_adapters() -> Result<Vec<NetworkAdapter>, String> {
        let out = Command::new("networksetup")
            .arg("-listallhardwareports")
            .output()
            .map_err(|e| format!("No se pudo ejecutar networksetup: {e}"))?;

        let text = String::from_utf8_lossy(&out.stdout);
        let mut adapters = Vec::new();
        let mut current_port = String::new();
        let mut current_dev = String::new();
        let mut current_mac = String::new();

        let flush = |port: &str, dev: &str, mac: &str, list: &mut Vec<NetworkAdapter>| {
            if port.is_empty() || dev.is_empty() || is_virtual_adapter(port, dev) {
                return;
            }
            let lower = port.to_lowercase();
            let adapter_type = if lower.contains("wi-fi") || lower.contains("airport") {
                "wifi"
            } else if lower.contains("ethernet") || lower.contains("lan") || lower.contains("usb") {
                "ethernet"
            } else {
                return;
            };

            let ifc = Command::new("ifconfig").arg(dev).output();
            let active = ifc
                .as_ref()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains("status: active"))
                .unwrap_or(false);
            if !active {
                return;
            }

            let info = Command::new("networksetup")
                .args(["-getinfo", port])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();

            let mut is_dhcp = true;
            let mut ip_address = String::new();
            let mut subnet_mask = "255.255.255.0".to_string();
            let mut gateway = String::new();

            for line in info.lines() {
                let l = line.trim();
                if l.starts_with("Manual Configuration") {
                    is_dhcp = false;
                } else if l.starts_with("DHCP Configuration") {
                    is_dhcp = true;
                } else if let Some(v) = l.strip_prefix("IP address:") {
                    ip_address = v.trim().to_string();
                } else if let Some(v) = l.strip_prefix("Subnet mask:") {
                    subnet_mask = v.trim().to_string();
                } else if let Some(v) = l.strip_prefix("Router:") {
                    let r = v.trim();
                    if r != "(null)" {
                        gateway = r.to_string();
                    }
                }
            }

            let dns_out = Command::new("networksetup")
                .args(["-getdnsservers", port])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
                .unwrap_or_default();
            let dns_servers: Vec<String> = dns_out
                .lines()
                .map(str::trim)
                .filter(|l| l.parse::<Ipv4Addr>().is_ok())
                .map(String::from)
                .collect();

            list.push(NetworkAdapter {
                id: port.to_string(),
                display_name: port.to_string(),
                device_name: dev.to_string(),
                adapter_type: adapter_type.to_string(),
                status: "connected".to_string(),
                is_dhcp,
                ip_address,
                subnet_mask,
                gateway,
                dns_servers,
                mac_address: mac.to_string(),
            });
        };

        for line in text.lines() {
            let l = line.trim();
            if let Some(v) = l.strip_prefix("Hardware Port:") {
                if !current_port.is_empty() {
                    flush(&current_port, &current_dev, &current_mac, &mut adapters);
                }
                current_port = v.trim().to_string();
                current_dev.clear();
                current_mac.clear();
            } else if let Some(v) = l.strip_prefix("Device:") {
                current_dev = v.trim().to_string();
            } else if let Some(v) = l.strip_prefix("Ethernet Address:") {
                current_mac = v.trim().to_string();
            }
        }
        if !current_port.is_empty() {
            flush(&current_port, &current_dev, &current_mac, &mut adapters);
        }

        Ok(adapters)
    }

    pub fn apply_config(cfg: &ValidatedConfig) -> Result<ApplyNetworkResponse, String> {
        let svc = sh_escape(&cfg.adapter_id);
        let shell_cmd = if cfg.is_dhcp {
            format!("networksetup -setdhcp {svc} && networksetup -setdnsservers {svc} Empty")
        } else {
            let ip = cfg.ip.as_deref().unwrap_or("");
            let mask = cfg.mask.as_deref().unwrap_or("255.255.255.0");
            let gw = cfg.gateway.as_deref().unwrap_or("");
            let set_ip = if gw.is_empty() {
                format!("networksetup -setmanual {svc} {ip} {mask}")
            } else {
                format!("networksetup -setmanual {svc} {ip} {mask} {gw}")
            };
            let set_dns = match (cfg.dns_primary.as_deref(), cfg.dns_secondary.as_deref()) {
                (Some(d1), Some(d2)) => format!("networksetup -setdnsservers {svc} {d1} {d2}"),
                (Some(d1), None) => format!("networksetup -setdnsservers {svc} {d1}"),
                _ => format!("networksetup -setdnsservers {svc} Empty"),
            };
            format!("{set_ip} && {set_dns}")
        };

        let escaped_for_as = shell_cmd.replace('\\', "\\\\").replace('"', "\\\"");
        let osa = format!("do shell script \"{escaped_for_as}\" with administrator privileges");

        let output = Command::new("osascript")
            .args(["-e", &osa])
            .output()
            .map_err(|e| format!("No se pudo ejecutar osascript: {e}"))?;

        if output.status.success() {
            let msg = if cfg.is_dhcp {
                format!("DHCP aplicado correctamente en '{}'.", cfg.adapter_id)
            } else {
                format!(
                    "IP fija {} aplicada correctamente en '{}'.",
                    cfg.ip.as_deref().unwrap_or(""),
                    cfg.adapter_id
                )
            };
            return Ok(ApplyNetworkResponse {
                success: true,
                message: msg,
            });
        }

        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.to_lowercase().contains("cancel") || stderr.contains("-128") {
            return Err("Operación cancelada por el usuario (se requieren privilegios de administrador).".to_string());
        }
        Err(format!("Error al aplicar configuración en macOS: {stderr}"))
    }
}
