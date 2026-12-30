# DataSolutions IT Tools

Aplicación de escritorio multiplataforma para técnicos IT y soporte de redes, desarrollada con **Tauri 2.0** (Rust + HTML/Tailwind CSS/Lucide) por **DataSolutions** ([datasolutions.ar](https://datasolutions.ar)).

---

## Características de la v1.4.1

- **Verificador de actualizaciones integrado (Nuevo en v1.4.1):**
  - Chequeo liviano y no bloqueante contra GitHub Releases al iniciar la app y de forma manual haciendo clic en el badge de versión, con aviso discreto y acceso directo a la descarga.
- **Puertos / CCTV y Descubrimiento Multimarca (v1.4):**
  - Escáner TCP concurrente por perfiles (**CCTV / Cámaras**, **IT / Redes** y **Personalizado** con rangos) con identificación de servicio/marca probable (Hikvision, Dahua, XMEye, RTSP, ONVIF, MikroTik, RDP, VNC, Web).
  - Descubrimiento automático de cámaras IP y NVRs compatibles con **ONVIF (WS-Discovery multicast `239.255.255.250:3702`)** con extracción de IP, puerto, XAddr y fabricante/modelo.
  - Botón directo **Abrir login Web** (`http://` / `https://`) tanto desde el escáner de puertos como desde la lista de cámaras ONVIF, más exportación a CSV.
- **Perfiles de IP guardados en Config. Red (Nuevo en v1.4.0):**
  - Guardá configuraciones personalizadas de IP fija (IP, Máscara, Gateway, DNS) con nombre propio, cargalas en 1 clic y mantenelas persistidas localmente entre reinicios.
- **Monitor Ping y Latencia:**
  - Ping continuo o por cantidad fija (`4`, `10`, `50` paquetes) con intervalo configurable (`1s`, `2s`, `5s`) y presets rápidos (Gateway actual, `8.8.8.8`, `1.1.1.1`).
  - Métricas en vivo: latencia actual, Mín / Prom / Máx, **Jitter (ms)** y porcentaje de **pérdida de paquetes** (`Enviados / Recibidos / Perdidos`).
  - Gráfico SVG en tiempo real de los últimos 60 paquetes con indicadores rojos de pérdida/timeout, tabla de registro coloreada por estabilidad y exportación nativa a CSV.
- **Wi-Fi Scanner y Análisis de Canales:**
  - Detección multiplataforma de redes inalámbricas (`netsh wlan` en Windows, `nmcli` en Linux, `system_profiler` en macOS) con soporte de auto-refresco cada 5 segundos.
  - Visualización de señal en porcentaje y dBm aproximados, banda (`2.4 GHz` / `5 GHz`), canal, tipo de seguridad (WPA3/WPA2/WEP/Abierta), BSSID y fabricante (OUI offline con ~40.500 prefijos IEEE).
  - Panel de congestión de canales (canales 1, 6 y 11 en 2.4 GHz) con sugerencia automática del canal menos congestionado, filtro por banda/texto y exportación nativa a CSV.
- **IP Scanner de Red Local:**
  - Escaneo concurrente ultrarrápido de rangos CIDR (`192.168.1.0/24`) o intervalos (`192.168.1.1 - 192.168.1.254`) autocompletados desde el adaptador activo.
  - Detección combinada mediante ICMP (ping) y sondeo TCP rápido en puertos frecuentes de IT y CCTV (`80, 443, 22, 554, 8000, 8291, 3389, 445`) para descubrir equipos que bloquean ping.
  - Lectura de tabla ARP multiplataforma (MAC), resolución de Hostname (reverse DNS no bloqueante) e identificación offline de fabricante (OUI: Hikvision, Dahua, MikroTik, Ubiquiti, TP-Link, Cisco, Apple, Raspberry Pi, etc.).
  - Buscador/filtro instantáneo, exportación a CSV y acciones rápidas por fila (copiar IP/MAC y abrir interfaz web `http://` / `https://`).
- **Configuración de Red (Config. Red):**
  - Detección automática de adaptadores de red **físicos y activos** (Ethernet y Wi-Fi), filtrando interfaces virtuales (Loopback, vEthernet, WSL, Docker, Hyper-V, etc.) y adaptadores desconectados.
  - Cambio rápido entre **DHCP** e **IP Fija**, detectando el estado actual del adaptador seleccionado.
  - Entrada de dirección IP en **4 bloques independientes** con salto automático al escribir 3 dígitos o pulsar `.`, validación `0–255` y soporte para pegar una IP completa.
  - Máscara de subred por defecto `255.255.255.0` (editable) y **Gateway autocompletado** con los primeros 3 bloques + `.1`.
  - Configuración opcional de **DNS** con botón rápido para `8.8.8.8` / `1.1.1.1` o modo automático.
  - **Presets rápidos de 1 clic** para redes frecuentes (`192.168.1.100` Hikvision/routers, `192.168.0.100` estándar y `192.168.88.100` MikroTik).
- **Barra inferior fija de diagnóstico:**
  - Muestra en todo momento la **IP local**, **Gateway** e **IP pública** (consultada en segundo plano sin bloquear la interfaz) junto al botón **Copiar diagnóstico**.
- **Elevación de privilegios bajo demanda (multiplataforma):**
  - **Windows:** solicita elevación UAC (`runas`) al aplicar cambios mediante `netsh` sin necesidad de abrir siempre la aplicación como administrador.
  - **Linux:** aplica cambios con `nmcli` (NetworkManager) mediante `pkexec`.
  - **macOS:** aplica cambios con `networksetup` mediante `osascript` (`with administrator privileges`).

---

## Hoja de ruta

| Módulo | Versión | Estado |
| --- | :---: | --- |
| **Config. Red** | `v1.0` | Disponible (con Perfiles guardados en v1.4) |
| **IP Scanner** | `v1.1` | Disponible |
| **Wi-Fi Scanner** | `v1.2` | Disponible |
| **Ping** | `v1.3` | Disponible |
| **Puertos / CCTV** | `v1.4` | Disponible |

---

## Desarrollo local

### Requisitos previos
- [Node.js](https://nodejs.org/) (v20 o superior)
- [Rust](https://www.rust-lang.org/) (v1.77.2 o superior)
- Dependencias de sistema de [Tauri 2.0](https://v2.tauri.app/start/prerequisites/)

### Comandos

```bash
# Instalar dependencias del frontend
npm install

# Ejecutar en modo desarrollo
npm run tauri dev

# Compilar paquete de producción
npm run tauri build
```

---

## Compilación y lanzamientos automáticos

El repositorio incluye un flujo de **GitHub Actions** (`.github/workflows/release.yml`) que compila y publica automáticamente al crear un tag `v*` (por ejemplo, `git tag v1.0.0 && git push origin v1.0.0`):

- **Windows:** Instalador NSIS (`.exe`) + versión portable (`.zip`)
- **Linux:** `.deb` y `.AppImage`
- **macOS:** `.dmg`

---

## Autoría y Licencia

Desarrollado por **DataSolutions** — [https://datasolutions.ar](https://datasolutions.ar)  
Distribuido bajo licencia [GNU General Public License v3.0 (GPL-3.0)](LICENSE) — © 2026 DataSolutions.
