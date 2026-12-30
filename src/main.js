import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  AlertCircle,
  AlertTriangle,
  Cable,
  Check,
  CheckCircle2,
  Copy,
  Download,
  EthernetPort,
  Globe,
  Info,
  Loader2,
  Network,
  Play,
  Radar,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Square,
  Wifi,
  Zap,
  createIcons,
} from "lucide";

const APP_ICONS = {
  Activity,
  AlertCircle,
  AlertTriangle,
  Cable,
  Check,
  CheckCircle2,
  Copy,
  Download,
  EthernetPort,
  Globe,
  Info,
  Loader2,
  Network,
  Play,
  Radar,
  RefreshCw,
  RotateCcw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Square,
  Wifi,
  Zap,
};

// ============================================================================
// Application State
// ============================================================================
const state = {
  adapters: [],
  selectedAdapterId: null,
  mode: "dhcp", // "dhcp" | "static"
  gatewayManuallyEdited: false,
  publicIp: null,
  publicIpStatus: "loading", // "loading" | "ok" | "offline"
  platform: "",
  applying: false,
  scan: {
    running: false,
    rangeManuallyEdited: false,
    hosts: [], // sorted numerically by ipNum
    scanned: 0,
    total: 0,
    filter: "",
    hasRun: false,
  },
  wifi: {
    scanning: false,
    networks: [],
    bandFilter: "all", // "all" | "2.4 GHz" | "5 GHz"
    filter: "",
    hasRun: false,
    autoRefresh: false,
    timerId: null,
  },
  activeTab: "network",
};

// ============================================================================
// DOM References
// ============================================================================
const els = {
  tabBtns: document.querySelectorAll(".tab-btn"),
  tabPanels: document.querySelectorAll(".tab-panel"),

  adapterLoading: document.getElementById("adapter-loading"),
  adapterEmpty: document.getElementById("adapter-empty"),
  adapterContent: document.getElementById("adapter-content"),
  adapterList: document.getElementById("adapter-list"),
  adapterMeta: document.getElementById("adapter-meta"),
  metaMode: document.getElementById("meta-mode"),
  metaMask: document.getElementById("meta-mask"),
  metaDns: document.getElementById("meta-dns"),
  metaMac: document.getElementById("meta-mac"),
  btnRefreshAdapters: document.getElementById("btn-refresh-adapters"),
  refreshIcon: document.getElementById("refresh-icon"),

  form: document.getElementById("network-form"),
  modeDhcp: document.getElementById("mode-dhcp"),
  modeStatic: document.getElementById("mode-static"),
  dhcpSection: document.getElementById("dhcp-section"),
  staticSection: document.getElementById("static-section"),

  octets: [0, 1, 2, 3].map((i) => document.getElementById(`ip-${i}`)),
  inputMask: document.getElementById("input-mask"),
  inputGateway: document.getElementById("input-gateway"),
  btnAutoGw: document.getElementById("btn-auto-gw"),
  inputDns1: document.getElementById("input-dns1"),
  inputDns2: document.getElementById("input-dns2"),
  btnDnsPublic: document.getElementById("btn-dns-public"),
  btnDnsClear: document.getElementById("btn-dns-clear"),
  presetBtns: document.querySelectorAll(".preset-btn"),

  feedbackBanner: document.getElementById("feedback-banner"),
  feedbackIcon: document.getElementById("feedback-icon"),
  feedbackText: document.getElementById("feedback-text"),
  btnApply: document.getElementById("btn-apply"),
  applyLabel: document.getElementById("apply-label"),

  diagStatusDot: document.getElementById("diag-status-dot"),
  diagLocalIp: document.getElementById("diag-local-ip"),
  diagGateway: document.getElementById("diag-gateway"),
  diagPublicIp: document.getElementById("diag-public-ip"),
  btnRefreshPublicIp: document.getElementById("btn-refresh-public-ip"),
  btnCopyDiag: document.getElementById("btn-copy-diag"),
  copyLabel: document.getElementById("copy-label"),

  // IP Scanner
  scanRange: document.getElementById("scan-range"),
  btnScanResetRange: document.getElementById("btn-scan-reset-range"),
  btnScanToggle: document.getElementById("btn-scan-toggle"),
  scanToggleLabel: document.getElementById("scan-toggle-label"),
  scanFilter: document.getElementById("scan-filter"),
  btnScanExport: document.getElementById("btn-scan-export"),
  scanProgressBar: document.getElementById("scan-progress-bar"),
  scanStatusText: document.getElementById("scan-status-text"),
  scanFoundBadge: document.getElementById("scan-found-badge"),
  scanErrorBanner: document.getElementById("scan-error-banner"),
  scanErrorIcon: document.getElementById("scan-error-icon"),
  scanErrorText: document.getElementById("scan-error-text"),
  scanTableBody: document.getElementById("scan-table-body"),
  scanEmptyState: document.getElementById("scan-empty-state"),
  scanEmptyTitle: document.getElementById("scan-empty-title"),
  scanEmptySubtitle: document.getElementById("scan-empty-subtitle"),

  // Wi-Fi Scanner
  btnWifiScan: document.getElementById("btn-wifi-scan"),
  wifiScanIcon: document.getElementById("wifi-scan-icon"),
  wifiScanLabel: document.getElementById("wifi-scan-label"),
  wifiAutoRefresh: document.getElementById("wifi-autorefresh"),
  wifiBandBtns: document.querySelectorAll(".wifi-band-btn"),
  wifiFilter: document.getElementById("wifi-filter"),
  btnWifiExport: document.getElementById("btn-wifi-export"),
  wifiCh1Count: document.getElementById("wifi-ch1-count"),
  wifiCh6Count: document.getElementById("wifi-ch6-count"),
  wifiCh11Count: document.getElementById("wifi-ch11-count"),
  wifiBestChVal: document.getElementById("wifi-best-ch-val"),
  wifiCountBadge: document.getElementById("wifi-count-badge"),
  wifiFeedbackBanner: document.getElementById("wifi-feedback-banner"),
  wifiFeedbackIcon: document.getElementById("wifi-feedback-icon"),
  wifiFeedbackText: document.getElementById("wifi-feedback-text"),
  wifiTableBody: document.getElementById("wifi-table-body"),
  wifiEmptyState: document.getElementById("wifi-empty-state"),
  wifiEmptyTitle: document.getElementById("wifi-empty-title"),
  wifiEmptySubtitle: document.getElementById("wifi-empty-subtitle"),
};

function renderIcons() {
  createIcons({ icons: APP_ICONS });
}

// ============================================================================
// Validation Helpers
// ============================================================================
function isValidOctet(val) {
  if (!/^\d{1,3}$/.test(val)) return false;
  const num = Number(val);
  return num >= 0 && num <= 255;
}

function isValidIpv4(ip) {
  const parts = ip.trim().split(".");
  if (parts.length !== 4) return false;
  return parts.every(isValidOctet);
}

function isValidSubnetMask(mask) {
  if (!isValidIpv4(mask)) return false;
  const parts = mask.trim().split(".").map(Number);
  const bits = ((parts[0] << 24) | (parts[1] << 16) | (parts[2] << 8) | parts[3]) >>> 0;
  if (bits === 0 || bits === 0xffffffff) return false;
  const inv = (~bits) >>> 0;
  return (inv & (inv + 1)) === 0;
}

function getIpFromOctets() {
  return els.octets.map((el) => el.value.trim()).join(".");
}

function setOctetsFromIp(ip) {
  const parts = (ip || "").split(".");
  els.octets.forEach((el, idx) => {
    el.value = parts[idx] ?? "";
    el.classList.remove("invalid");
  });
}

function autoFillGatewayFromOctets(force = false) {
  if (state.gatewayManuallyEdited && !force) return;
  const o0 = els.octets[0].value.trim();
  const o1 = els.octets[1].value.trim();
  const o2 = els.octets[2].value.trim();
  if (isValidOctet(o0) && isValidOctet(o1) && isValidOctet(o2)) {
    els.inputGateway.value = `${o0}.${o1}.${o2}.1`;
    els.inputGateway.classList.remove("invalid");
  }
}

// ============================================================================
// Feedback UI
// ============================================================================
function showFeedback(type, message) {
  els.feedbackBanner.classList.remove(
    "hidden",
    "bg-emerald-500/12",
    "border",
    "border-emerald-500/30",
    "text-emerald-200",
    "bg-rose-500/12",
    "border-rose-500/30",
    "text-rose-200",
    "bg-sky-500/12",
    "border-sky-500/30",
    "text-sky-200"
  );

  if (type === "success") {
    els.feedbackBanner.classList.add("bg-emerald-500/12", "border", "border-emerald-500/30", "text-emerald-200");
    els.feedbackIcon.innerHTML = `<i data-lucide="check-circle-2" class="w-4 h-4 text-emerald-400"></i>`;
  } else if (type === "error") {
    els.feedbackBanner.classList.add("bg-rose-500/12", "border", "border-rose-500/30", "text-rose-200");
    els.feedbackIcon.innerHTML = `<i data-lucide="alert-circle" class="w-4 h-4 text-rose-400"></i>`;
  } else {
    els.feedbackBanner.classList.add("bg-sky-500/12", "border", "border-sky-500/30", "text-sky-200");
    els.feedbackIcon.innerHTML = `<i data-lucide="info" class="w-4 h-4 text-sky-400"></i>`;
  }

  els.feedbackText.textContent = message;
  renderIcons();
}

function clearFeedback() {
  els.feedbackBanner.classList.add("hidden");
}

// ============================================================================
// Mode Toggle & Form Sync
// ============================================================================
function setMode(mode) {
  state.mode = mode;
  const isStatic = mode === "static";
  els.modeDhcp.classList.toggle("active", !isStatic);
  els.modeStatic.classList.toggle("active", isStatic);
  els.dhcpSection.classList.toggle("hidden", isStatic);
  els.staticSection.classList.toggle("hidden", !isStatic);
}

function getSelectedAdapter() {
  return state.adapters.find((a) => a.id === state.selectedAdapterId) || null;
}

function populateFormFromAdapter(adapter) {
  if (!adapter) {
    els.adapterMeta.classList.add("hidden");
    els.btnApply.disabled = true;
    return;
  }

  els.btnApply.disabled = false;
  els.adapterMeta.classList.remove("hidden");
  els.metaMode.textContent = adapter.isDhcp ? "DHCP (Automático)" : "IP Fija (Manual)";
  els.metaMask.textContent = adapter.subnetMask || "255.255.255.0";
  els.metaDns.textContent =
    adapter.dnsServers && adapter.dnsServers.length > 0
      ? adapter.dnsServers.join(", ")
      : "Automático";
  els.metaMac.textContent = adapter.macAddress || "—";

  setMode(adapter.isDhcp ? "dhcp" : "static");

  if (adapter.ipAddress && isValidIpv4(adapter.ipAddress)) {
    setOctetsFromIp(adapter.ipAddress);
  } else {
    setOctetsFromIp("");
  }

  els.inputMask.value = adapter.subnetMask || "255.255.255.0";
  els.inputMask.classList.remove("invalid");

  if (adapter.gateway && isValidIpv4(adapter.gateway)) {
    els.inputGateway.value = adapter.gateway;
    state.gatewayManuallyEdited = false;
  } else {
    els.inputGateway.value = "";
    state.gatewayManuallyEdited = false;
    autoFillGatewayFromOctets(true);
  }
  els.inputGateway.classList.remove("invalid");

  // Only pre-fill DNS inputs when the adapter is already static
  if (!adapter.isDhcp && adapter.dnsServers && adapter.dnsServers.length > 0) {
    els.inputDns1.value = adapter.dnsServers[0] || "";
    els.inputDns2.value = adapter.dnsServers[1] || "";
  } else {
    els.inputDns1.value = "";
    els.inputDns2.value = "";
  }
  els.inputDns1.classList.remove("invalid");
  els.inputDns2.classList.remove("invalid");
}

// ============================================================================
// Render Adapters & Diagnostic Bar
// ============================================================================
function renderAdapters() {
  els.adapterList.innerHTML = "";

  if (state.adapters.length === 0) {
    els.adapterEmpty.classList.remove("hidden");
    els.adapterContent.classList.add("hidden");
    updateDiagnosticBar();
    els.btnApply.disabled = true;
    return;
  }

  els.adapterEmpty.classList.add("hidden");
  els.adapterContent.classList.remove("hidden");

  for (const adapter of state.adapters) {
    const isSelected = adapter.id === state.selectedAdapterId;
    const isWifi = adapter.adapterType === "wifi";
    const card = document.createElement("button");
    card.type = "button";
    card.className = `adapter-card ${isSelected ? "selected" : ""}`;
    card.innerHTML = `
      <div class="flex items-center gap-2.5 min-w-0">
        <div class="w-8 h-8 rounded-lg flex items-center justify-center shrink-0 ${
          isSelected
            ? "bg-teal-500/20 text-teal-300 border border-teal-500/40"
            : "bg-slate-800/90 text-slate-400 border border-slate-700/70"
        }">
          <i data-lucide="${isWifi ? "wifi" : "ethernet-port"}" class="w-4 h-4"></i>
        </div>
        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <span class="text-sm font-semibold text-white truncate">${escapeHtml(adapter.displayName)}</span>
            <span class="px-1.5 py-0.5 text-[10px] font-medium rounded ${
              adapter.isDhcp
                ? "bg-sky-500/15 text-sky-300 border border-sky-500/30"
                : "bg-amber-500/15 text-amber-300 border border-amber-500/30"
            }">
              ${adapter.isDhcp ? "DHCP" : "IP Fija"}
            </span>
          </div>
          <p class="text-[11px] text-slate-400 truncate">${escapeHtml(adapter.deviceName || (isWifi ? "Wi-Fi" : "Ethernet"))}</p>
        </div>
      </div>
      <div class="text-right shrink-0">
        <span class="block font-mono text-xs font-semibold ${
          adapter.ipAddress ? "text-teal-300" : "text-slate-500"
        }">${escapeHtml(adapter.ipAddress || "Sin IP")}</span>
        <span class="block text-[10px] text-slate-500">${isWifi ? "Wi-Fi" : "Ethernet"}</span>
      </div>
    `;

    card.addEventListener("click", () => {
      state.selectedAdapterId = adapter.id;
      clearFeedback();
      renderAdapters();
      populateFormFromAdapter(adapter);
      updateDiagnosticBar();
    });

    els.adapterList.appendChild(card);
  }

  renderIcons();
  updateDiagnosticBar();
  syncDefaultScanRange(false);
}

function updateDiagnosticBar() {
  const adapter = getSelectedAdapter() || state.adapters[0] || null;
  if (adapter && adapter.ipAddress) {
    els.diagLocalIp.textContent = adapter.ipAddress;
    els.diagGateway.textContent = adapter.gateway || "Sin gateway";
    els.diagStatusDot.className = "w-2 h-2 rounded-full bg-teal-400";
  } else {
    els.diagLocalIp.textContent = "Sin conexión";
    els.diagGateway.textContent = "—";
    els.diagStatusDot.className = "w-2 h-2 rounded-full bg-amber-400";
  }
}

function escapeHtml(str) {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

// ============================================================================
// Backend Calls
// ============================================================================
async function loadAdapters(keepSelection = true) {
  els.adapterLoading.classList.remove("hidden");
  els.adapterEmpty.classList.add("hidden");
  els.refreshIcon.classList.add("animate-spin");

  try {
    const adapters = await invoke("list_network_adapters");
    state.adapters = Array.isArray(adapters) ? adapters : [];

    if (state.adapters.length > 0) {
      const stillExists =
        keepSelection && state.adapters.some((a) => a.id === state.selectedAdapterId);
      if (!stillExists) {
        state.selectedAdapterId = state.adapters[0].id;
      }
      renderAdapters();
      populateFormFromAdapter(getSelectedAdapter());
    } else {
      state.selectedAdapterId = null;
      renderAdapters();
    }
  } catch (err) {
    showFeedback("error", `Error al listar adaptadores: ${err}`);
  } finally {
    els.adapterLoading.classList.add("hidden");
    els.refreshIcon.classList.remove("animate-spin");
  }
}

async function loadPublicIp() {
  state.publicIpStatus = "loading";
  els.diagPublicIp.textContent = "Consultando...";
  els.diagPublicIp.className = "font-mono font-medium text-slate-400";

  try {
    const info = await invoke("get_public_ip");
    if (info && info.ip) {
      state.publicIp = info.ip;
      state.publicIpStatus = "ok";
      els.diagPublicIp.textContent = info.ip;
      els.diagPublicIp.className = "font-mono font-medium text-teal-300";
    } else {
      state.publicIp = null;
      state.publicIpStatus = "offline";
      els.diagPublicIp.textContent = "Sin conexión";
      els.diagPublicIp.className = "font-mono font-medium text-slate-500";
    }
  } catch {
    state.publicIp = null;
    state.publicIpStatus = "offline";
    els.diagPublicIp.textContent = "Sin conexión";
    els.diagPublicIp.className = "font-mono font-medium text-slate-500";
  }
}

async function handleApply(event) {
  event.preventDefault();
  if (state.applying) return;

  const adapter = getSelectedAdapter();
  if (!adapter) {
    showFeedback("error", "Seleccioná un adaptador de red activo antes de aplicar.");
    return;
  }

  clearFeedback();
  let payload = {
    adapterId: adapter.id,
    mode: state.mode,
    ipAddress: null,
    subnetMask: null,
    gateway: null,
    dnsPrimary: null,
    dnsSecondary: null,
  };

  if (state.mode === "static") {
    let octetsValid = true;
    els.octets.forEach((el) => {
      const ok = isValidOctet(el.value.trim());
      el.classList.toggle("invalid", !ok);
      if (!ok) octetsValid = false;
    });

    if (!octetsValid) {
      showFeedback("error", "Completá los 4 bloques de la dirección IP con valores entre 0 y 255.");
      return;
    }

    const ip = getIpFromOctets();
    const mask = els.inputMask.value.trim() || "255.255.255.0";
    const gw = els.inputGateway.value.trim();
    const dns1 = els.inputDns1.value.trim();
    const dns2 = els.inputDns2.value.trim();

    if (!isValidSubnetMask(mask)) {
      els.inputMask.classList.add("invalid");
      showFeedback("error", "La máscara de subred no es válida (ej. 255.255.255.0).");
      return;
    }
    els.inputMask.classList.remove("invalid");

    if (gw && !isValidIpv4(gw)) {
      els.inputGateway.classList.add("invalid");
      showFeedback("error", "La dirección de Gateway no es una IPv4 válida.");
      return;
    }
    els.inputGateway.classList.remove("invalid");

    if (dns1 && !isValidIpv4(dns1)) {
      els.inputDns1.classList.add("invalid");
      showFeedback("error", "El DNS primario no es una IPv4 válida.");
      return;
    }
    els.inputDns1.classList.remove("invalid");

    if (dns2 && !isValidIpv4(dns2)) {
      els.inputDns2.classList.add("invalid");
      showFeedback("error", "El DNS secundario no es una IPv4 válida.");
      return;
    }
    if (dns2 && !dns1) {
      els.inputDns1.classList.add("invalid");
      showFeedback("error", "Ingresá primero un DNS primario para usar un DNS secundario.");
      return;
    }
    els.inputDns2.classList.remove("invalid");

    payload = {
      ...payload,
      ipAddress: ip,
      subnetMask: mask,
      gateway: gw || null,
      dnsPrimary: dns1 || null,
      dnsSecondary: dns2 || null,
    };
  }

  state.applying = true;
  els.btnApply.disabled = true;
  els.applyLabel.textContent = "Aplicando...";
  showFeedback("info", "Solicitando permisos de administrador y aplicando configuración...");

  try {
    const res = await invoke("apply_network_config", { request: payload });
    showFeedback("success", res.message || "Configuración aplicada correctamente.");

    // Give the OS a moment to refresh the interface IP state
    await new Promise((r) => setTimeout(r, 1400));
    await loadAdapters(true);
    loadPublicIp();
  } catch (err) {
    showFeedback("error", String(err));
  } finally {
    state.applying = false;
    els.btnApply.disabled = state.adapters.length === 0;
    els.applyLabel.textContent = "Aplicar configuración";
  }
}

// ============================================================================
// Event Listeners
// ============================================================================
function setupTabs() {
  els.tabBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      const target = btn.dataset.tab;
      state.activeTab = target;
      els.tabBtns.forEach((b) => b.classList.toggle("active", b === btn));
      els.tabPanels.forEach((p) => {
        p.classList.toggle("hidden", p.id !== `panel-${target}`);
      });

      if (target === "wifi-scanner" && !state.wifi.hasRun && !state.wifi.scanning) {
        runWifiScan();
      }
      syncWifiAutoRefreshTimer();
    });
  });
}

function setupOctetInputs() {
  els.octets.forEach((input, idx) => {
    input.addEventListener("keydown", (e) => {
      if (e.key === "." || e.key === "Decimal") {
        e.preventDefault();
        if (idx < 3 && input.value.trim().length > 0) {
          els.octets[idx + 1].focus();
          els.octets[idx + 1].select();
        }
        return;
      }

      if (e.key === "Backspace" && input.value === "" && idx > 0) {
        els.octets[idx - 1].focus();
        return;
      }

      if (e.key === "ArrowRight" && input.selectionStart === input.value.length && idx < 3) {
        els.octets[idx + 1].focus();
      } else if (e.key === "ArrowLeft" && input.selectionStart === 0 && idx > 0) {
        els.octets[idx - 1].focus();
      }
    });

    input.addEventListener("input", () => {
      // Keep digits only
      let clean = input.value.replace(/\D/g, "").slice(0, 3);
      if (clean !== "" && Number(clean) > 255) {
        input.classList.add("invalid");
      } else {
        input.classList.remove("invalid");
      }
      input.value = clean;

      if (idx < 3) {
        autoFillGatewayFromOctets(false);
      }

      // Auto-advance when 3 digits entered and valid
      if (clean.length === 3 && Number(clean) <= 255 && idx < 3) {
        els.octets[idx + 1].focus();
        els.octets[idx + 1].select();
      }
    });

    // Support pasting full IPv4 into any octet box
    input.addEventListener("paste", (e) => {
      const pasted = (e.clipboardData || window.clipboardData).getData("text").trim();
      if (isValidIpv4(pasted)) {
        e.preventDefault();
        setOctetsFromIp(pasted);
        state.gatewayManuallyEdited = false;
        autoFillGatewayFromOctets(true);
        els.octets[3].focus();
      }
    });
  });
}

function setupControls() {
  els.modeDhcp.addEventListener("click", () => {
    setMode("dhcp");
    clearFeedback();
  });

  els.modeStatic.addEventListener("click", () => {
    setMode("static");
    clearFeedback();
  });

  els.inputGateway.addEventListener("input", () => {
    state.gatewayManuallyEdited = true;
    els.inputGateway.classList.remove("invalid");
  });

  els.btnAutoGw.addEventListener("click", () => {
    state.gatewayManuallyEdited = false;
    autoFillGatewayFromOctets(true);
  });

  els.presetBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      setMode("static");
      setOctetsFromIp(btn.dataset.ip);
      els.inputMask.value = btn.dataset.mask || "255.255.255.0";
      els.inputMask.classList.remove("invalid");
      els.inputGateway.value = btn.dataset.gw || "";
      els.inputGateway.classList.remove("invalid");
      state.gatewayManuallyEdited = false;
      clearFeedback();
    });
  });

  els.btnDnsPublic.addEventListener("click", () => {
    els.inputDns1.value = "8.8.8.8";
    els.inputDns2.value = "1.1.1.1";
    els.inputDns1.classList.remove("invalid");
    els.inputDns2.classList.remove("invalid");
  });

  els.btnDnsClear.addEventListener("click", () => {
    els.inputDns1.value = "";
    els.inputDns2.value = "";
    els.inputDns1.classList.remove("invalid");
    els.inputDns2.classList.remove("invalid");
  });

  els.btnRefreshAdapters.addEventListener("click", () => {
    clearFeedback();
    loadAdapters(true);
  });

  els.btnRefreshPublicIp.addEventListener("click", () => {
    loadPublicIp();
  });

  els.form.addEventListener("submit", handleApply);

  els.btnCopyDiag.addEventListener("click", async () => {
    const adapter = getSelectedAdapter() || state.adapters[0] || null;
    const lines = [
      "=== Diagnóstico de Red — DataSolutions IT Tools v1.2.0 ===",
      `Sistema: ${state.platform || "Desconocido"}`,
      `Adaptador: ${adapter ? `${adapter.displayName} (${adapter.adapterType === "wifi" ? "Wi-Fi" : "Ethernet"})` : "Sin adaptador activo"}`,
      `Modo: ${adapter ? (adapter.isDhcp ? "DHCP" : "IP Fija") : "—"}`,
      `IP Local: ${adapter?.ipAddress || "Sin conexión"}`,
      `Máscara: ${adapter?.subnetMask || "—"}`,
      `Gateway: ${adapter?.gateway || "—"}`,
      `DNS: ${adapter?.dnsServers?.length ? adapter.dnsServers.join(", ") : "Automático"}`,
      `IP Pública: ${state.publicIp || "Sin conexión"}`,
    ];

    try {
      await navigator.clipboard.writeText(lines.join("\n"));
      els.copyLabel.textContent = "¡Copiado!";
      setTimeout(() => {
        els.copyLabel.textContent = "Copiar diagnóstico";
      }, 1800);
    } catch {
      showFeedback("error", "No se pudo copiar al portapapeles.");
    }
  });
}

// ============================================================================
// IP Scanner Module (v1.1.0)
// ============================================================================
const PORT_META = {
  80: { label: "80", title: "HTTP (Web)", cls: "bg-teal-500/15 text-teal-300 border border-teal-500/30" },
  443: { label: "443", title: "HTTPS (Web Segura)", cls: "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30" },
  22: { label: "22", title: "SSH", cls: "bg-sky-500/15 text-sky-300 border border-sky-500/30" },
  554: { label: "554", title: "RTSP (Video / Cámaras)", cls: "bg-amber-500/15 text-amber-300 border border-amber-500/30" },
  8000: { label: "8000", title: "Hikvision / Servicio", cls: "bg-orange-500/15 text-orange-300 border border-orange-500/30" },
  8081: { label: "8081", title: "SonOff / eWeLink LAN", cls: "bg-lime-500/15 text-lime-300 border border-lime-500/30" },
  8291: { label: "8291", title: "MikroTik WinBox", cls: "bg-indigo-500/15 text-indigo-300 border border-indigo-500/30" },
  3389: { label: "3389", title: "RDP (Escritorio Remoto)", cls: "bg-purple-500/15 text-purple-300 border border-purple-500/30" },
  445: { label: "445", title: "SMB (Carpetas compartidas)", cls: "bg-slate-700/70 text-slate-300 border border-slate-600/70" },
};

function computeCidrFromAdapter(adapter) {
  if (!adapter || !adapter.ipAddress || !isValidIpv4(adapter.ipAddress)) {
    return "192.168.1.0/24";
  }
  const ipParts = adapter.ipAddress.split(".").map(Number);
  const maskStr = adapter.subnetMask && isValidSubnetMask(adapter.subnetMask)
    ? adapter.subnetMask
    : "255.255.255.0";
  const maskParts = maskStr.split(".").map(Number);

  const ipBits = ((ipParts[0] << 24) | (ipParts[1] << 16) | (ipParts[2] << 8) | ipParts[3]) >>> 0;
  const maskBits = ((maskParts[0] << 24) | (maskParts[1] << 16) | (maskParts[2] << 8) | maskParts[3]) >>> 0;

  // Count 1-bits for prefix; clamp to /24 if subnet is larger than /22 for practical LAN scanning
  let prefix = 0;
  let m = maskBits;
  while (m !== 0) {
    prefix += m & 1;
    m >>>= 1;
  }
  if (prefix < 22 || prefix > 30) {
    return `${ipParts[0]}.${ipParts[1]}.${ipParts[2]}.0/24`;
  }

  const netBits = (ipBits & maskBits) >>> 0;
  const netIp = [
    (netBits >>> 24) & 255,
    (netBits >>> 16) & 255,
    (netBits >>> 8) & 255,
    netBits & 255,
  ].join(".");
  return `${netIp}/${prefix}`;
}

function syncDefaultScanRange(force = false) {
  if (state.scan.rangeManuallyEdited && !force) return;
  const adapter = getSelectedAdapter() || state.adapters[0] || null;
  els.scanRange.value = computeCidrFromAdapter(adapter);
}

function showScanFeedback(type, msg) {
  els.scanErrorBanner.classList.remove(
    "hidden",
    "bg-rose-500/12",
    "border",
    "border-rose-500/30",
    "text-rose-200",
    "bg-emerald-500/12",
    "border-emerald-500/30",
    "text-emerald-200"
  );
  if (type === "success") {
    els.scanErrorBanner.classList.add(
      "bg-emerald-500/12",
      "border",
      "border-emerald-500/30",
      "text-emerald-200"
    );
    els.scanErrorIcon.innerHTML = `<i data-lucide="check-circle-2" class="w-3.5 h-3.5 text-emerald-400"></i>`;
  } else {
    els.scanErrorBanner.classList.add(
      "bg-rose-500/12",
      "border",
      "border-rose-500/30",
      "text-rose-200"
    );
    els.scanErrorIcon.innerHTML = `<i data-lucide="alert-circle" class="w-3.5 h-3.5 text-rose-400"></i>`;
  }
  els.scanErrorText.textContent = msg;
  els.scanErrorText.title = msg;
  renderIcons();
}

function showScanError(msg) {
  showScanFeedback("error", msg);
}

function clearScanError() {
  els.scanErrorBanner.classList.add("hidden");
}

function updateScanButtonUI() {
  const running = state.scan.running;
  els.scanRange.disabled = running;
  els.btnScanResetRange.disabled = running;

  if (running) {
    els.btnScanToggle.className =
      "inline-flex items-center justify-center gap-1.5 px-4 py-1.5 rounded-xl text-xs font-semibold bg-rose-500 hover:bg-rose-400 text-white shadow-md shadow-rose-950/40 transition-all cursor-pointer shrink-0";
    els.btnScanToggle.innerHTML = `<i data-lucide="square" class="w-3.5 h-3.5"></i><span>Detener</span>`;
  } else {
    els.btnScanToggle.className =
      "inline-flex items-center justify-center gap-1.5 px-4 py-1.5 rounded-xl text-xs font-semibold bg-gradient-to-r from-teal-500 to-cyan-600 hover:from-teal-400 hover:to-cyan-500 text-slate-950 shadow-md shadow-teal-950/40 transition-all cursor-pointer shrink-0";
    els.btnScanToggle.innerHTML = `<i data-lucide="play" class="w-3.5 h-3.5"></i><span>Escanear</span>`;
  }
  renderIcons();
}

function getFilteredScanHosts() {
  const q = state.scan.filter.trim().toLowerCase();
  if (!q) return state.scan.hosts;
  return state.scan.hosts.filter((h) => {
    const portsStr = (h.ports || []).join(" ");
    return (
      h.ip.toLowerCase().includes(q) ||
      (h.mac || "").toLowerCase().includes(q) ||
      (h.vendor || "").toLowerCase().includes(q) ||
      (h.hostname || "").toLowerCase().includes(q) ||
      portsStr.includes(q)
    );
  });
}

function renderScanTable() {
  const rows = getFilteredScanHosts();
  els.btnScanExport.disabled = state.scan.hosts.length === 0;
  els.scanFoundBadge.textContent = `${state.scan.hosts.length} ${state.scan.hosts.length === 1 ? "activo" : "activos"}`;

  if (rows.length === 0) {
    els.scanTableBody.innerHTML = "";
    els.scanEmptyState.classList.remove("hidden");
    if (state.scan.running) {
      els.scanEmptyTitle.textContent = "Escaneando la red...";
      els.scanEmptySubtitle.textContent = "Los dispositivos activos aparecerán aquí en tiempo real.";
    } else if (state.scan.hasRun && state.scan.hosts.length > 0 && state.scan.filter.trim()) {
      els.scanEmptyTitle.textContent = "Sin coincidencias para el filtro aplicado";
      els.scanEmptySubtitle.textContent = "Probá con otra IP, MAC, fabricante o nombre de host.";
    } else if (state.scan.hasRun) {
      els.scanEmptyTitle.textContent = "No se encontraron equipos activos en este rango";
      els.scanEmptySubtitle.textContent = "Verificá que la subred coincida con el adaptador conectado.";
    } else {
      els.scanEmptyTitle.textContent = "Presioná Escanear para descubrir equipos en la red local";
      els.scanEmptySubtitle.textContent =
        "Detecta dispositivos por ARP (Capa 2), ICMP y puertos TCP (80, 443, 22, 554, 8000, 8081, 8291, 3389, 445) con MAC, Hostname y OUI.";
    }
    return;
  }

  els.scanEmptyState.classList.add("hidden");

  const fragment = document.createDocumentFragment();
  for (const host of rows) {
    const tr = document.createElement("tr");
    tr.className = "hover:bg-slate-800/40 transition-colors";

    const latencyBadge =
      host.latencyMs != null
        ? `<span class="font-mono text-[11px] font-medium ${
            host.latencyMs <= 10
              ? "text-emerald-300"
              : host.latencyMs <= 50
                ? "text-teal-300"
                : "text-amber-300"
          }">${host.latencyMs} ms</span>`
        : `<span class="text-slate-600">—</span>`;

    const portsHtml =
      host.ports && host.ports.length > 0
        ? `<div class="flex flex-wrap gap-1">${host.ports
            .map((p) => {
              const meta = PORT_META[p] || {
                label: String(p),
                title: `Puerto ${p}`,
                cls: "bg-slate-800 text-slate-300 border border-slate-700",
              };
              return `<span class="port-badge ${meta.cls}" title="${escapeHtml(meta.title)}">${meta.label}</span>`;
            })
            .join("")}</div>`
        : `<span class="text-slate-600">—</span>`;

    const has80 = host.ports && host.ports.includes(80);
    const has443 = host.ports && host.ports.includes(443);
    const webUrl = has80 ? `http://${host.ip}` : has443 ? `https://${host.ip}` : null;

    tr.innerHTML = `
      <td class="py-2 pl-4 pr-2 font-mono font-semibold text-white whitespace-nowrap">${escapeHtml(host.ip)}</td>
      <td class="py-2 px-2 whitespace-nowrap">${latencyBadge}</td>
      <td class="py-2 px-2 text-slate-300 max-w-[160px] truncate" title="${escapeHtml(host.hostname || "")}">
        ${host.hostname ? escapeHtml(host.hostname) : '<span class="text-slate-600">—</span>'}
      </td>
      <td class="py-2 px-2 font-mono text-[11px] text-slate-300 whitespace-nowrap">
        ${host.mac ? escapeHtml(host.mac) : '<span class="text-slate-600">—</span>'}
      </td>
      <td class="py-2 px-2 max-w-[155px] truncate" title="${escapeHtml(host.vendor || "")}">
        ${
          host.vendor
            ? `<span class="text-slate-200">${escapeHtml(host.vendor)}</span>`
            : '<span class="text-slate-600">—</span>'
        }
      </td>
      <td class="py-2 px-2">${portsHtml}</td>
      <td class="py-2 pl-2 pr-4 text-right whitespace-nowrap">
        <div class="inline-flex items-center justify-end gap-1">
          <button type="button" class="row-action-btn" data-copy="${escapeHtml(host.ip)}" title="Copiar IP">
            <i data-lucide="copy" class="w-3 h-3"></i>
            <span>IP</span>
          </button>
          ${
            host.mac
              ? `<button type="button" class="row-action-btn" data-copy="${escapeHtml(host.mac)}" title="Copiar MAC">
                   <i data-lucide="copy" class="w-3 h-3"></i>
                   <span>MAC</span>
                 </button>`
              : ""
          }
          ${
            webUrl
              ? `<button type="button" class="row-action-btn web-btn" data-open-url="${escapeHtml(webUrl)}" title="Abrir ${escapeHtml(webUrl)}">
                   <i data-lucide="globe" class="w-3 h-3"></i>
                   <span>Web</span>
                 </button>`
              : ""
          }
        </div>
      </td>
    `;

    fragment.appendChild(tr);
  }

  els.scanTableBody.innerHTML = "";
  els.scanTableBody.appendChild(fragment);
  renderIcons();
}

async function exportScanCsv() {
  const rows = getFilteredScanHosts();
  if (rows.length === 0) return;

  const csvCell = (val) => {
    const str = String(val ?? "");
    if (/[",\n\r]/.test(str)) {
      return `"${str.replace(/"/g, '""')}"`;
    }
    return str;
  };

  const header = ["IP", "Latencia (ms)", "Hostname", "MAC", "Fabricante", "Puertos"];
  const lines = [header.join(",")];
  for (const h of rows) {
    lines.push(
      [
        csvCell(h.ip),
        csvCell(h.latencyMs ?? ""),
        csvCell(h.hostname || ""),
        csvCell(h.mac || ""),
        csvCell(h.vendor || ""),
        csvCell((h.ports || []).join(" ")),
      ].join(",")
    );
  }

  const now = new Date();
  const stamp = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, "0")}${String(now.getDate()).padStart(2, "0")}-${String(now.getHours()).padStart(2, "0")}${String(now.getMinutes()).padStart(2, "0")}`;
  const filename = `ip-scan-${stamp}.csv`;
  const content = lines.join("\r\n");

  clearScanError();
  els.btnScanExport.disabled = true;
  try {
    const savedPath = await invoke("save_csv_file", { filename, content });
    if (savedPath) {
      showScanFeedback("success", `CSV guardado en: ${savedPath}`);
    }
  } catch (err) {
    showScanError(`No se pudo exportar el CSV: ${err}`);
  } finally {
    els.btnScanExport.disabled = state.scan.hosts.length === 0;
  }
}

async function toggleScan() {
  if (state.scan.running) {
    try {
      await invoke("stop_ip_scan");
      els.scanStatusText.textContent = "Deteniendo escaneo...";
    } catch (err) {
      showScanError(String(err));
    }
    return;
  }

  clearScanError();
  const range = els.scanRange.value.trim();
  if (!range) {
    showScanError("Ingresá un rango de red (ej. 192.168.1.0/24).");
    return;
  }

  state.scan.hosts = [];
  state.scan.scanned = 0;
  state.scan.total = 0;
  state.scan.hasRun = true;
  state.scan.running = true;
  els.scanProgressBar.style.width = "0%";
  els.scanStatusText.textContent = "Iniciando escaneo...";
  updateScanButtonUI();
  renderScanTable();

  try {
    const info = await invoke("start_ip_scan", { range });
    state.scan.total = info.totalHosts;
    els.scanStatusText.textContent = `Escaneando 0 / ${info.totalHosts} (0%)`;
  } catch (err) {
    state.scan.running = false;
    updateScanButtonUI();
    els.scanStatusText.textContent = "Error al iniciar";
    showScanError(String(err));
    renderScanTable();
  }
}

async function setupScanner() {
  els.scanRange.addEventListener("input", () => {
    state.scan.rangeManuallyEdited = true;
    clearScanError();
  });

  els.scanRange.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      if (!state.scan.running) toggleScan();
    }
  });

  els.btnScanResetRange.addEventListener("click", () => {
    state.scan.rangeManuallyEdited = false;
    syncDefaultScanRange(true);
    clearScanError();
  });

  els.btnScanToggle.addEventListener("click", toggleScan);

  els.scanFilter.addEventListener("input", () => {
    state.scan.filter = els.scanFilter.value;
    renderScanTable();
  });

  els.btnScanExport.addEventListener("click", exportScanCsv);

  // Delegated click handler for Copy IP/MAC & Open Web buttons
  els.scanTableBody.addEventListener("click", async (e) => {
    const copyBtn = e.target.closest("[data-copy]");
    if (copyBtn) {
      const val = copyBtn.getAttribute("data-copy");
      try {
        await navigator.clipboard.writeText(val);
        const origHtml = copyBtn.innerHTML;
        copyBtn.innerHTML = `<i data-lucide="check" class="w-3 h-3 text-emerald-400"></i><span>OK</span>`;
        renderIcons();
        setTimeout(() => {
          copyBtn.innerHTML = origHtml;
          renderIcons();
        }, 1200);
      } catch {
        showScanError("No se pudo copiar al portapapeles.");
      }
      return;
    }

    const webBtn = e.target.closest("[data-open-url]");
    if (webBtn) {
      const url = webBtn.getAttribute("data-open-url");
      try {
        await invoke("open_external_url", { url });
      } catch (err) {
        showScanError(`No se pudo abrir ${url}: ${err}`);
      }
    }
  });

  // Real-time Rust scan events
  await listen("ip-scan-host", (event) => {
    const host = event.payload;
    const idx = state.scan.hosts.findIndex((h) => h.ip === host.ip);
    if (idx >= 0) {
      state.scan.hosts[idx] = host;
    } else {
      state.scan.hosts.push(host);
      state.scan.hosts.sort((a, b) => a.ipNum - b.ipNum);
    }
    renderScanTable();
  });

  await listen("ip-scan-progress", (event) => {
    const { scanned, total } = event.payload;
    state.scan.scanned = scanned;
    state.scan.total = total;
    const pct = total > 0 ? Math.min(100, Math.round((scanned / total) * 100)) : 0;
    els.scanProgressBar.style.width = `${pct}%`;
    els.scanStatusText.textContent = `Escaneando ${scanned} / ${total} (${pct}%)`;
  });

  await listen("ip-scan-arp-refresh", (event) => {
    const entries = event.payload || [];
    if (!Array.isArray(entries) || entries.length === 0) return;
    const map = new Map(entries.map((e) => [e.ip, e]));
    let changed = false;
    for (const host of state.scan.hosts) {
      if (!host.mac && map.has(host.ip)) {
        const entry = map.get(host.ip);
        host.mac = entry.mac;
        if (!host.vendor && entry.vendor) {
          host.vendor = entry.vendor;
        }
        changed = true;
      }
    }
    if (changed) renderScanTable();
  });

  await listen("ip-scan-done", (event) => {
    const { scanned, total, cancelled, elapsedMs } = event.payload;
    state.scan.running = false;
    updateScanButtonUI();
    const secs = (elapsedMs / 1000).toFixed(1);
    if (cancelled) {
      els.scanStatusText.textContent = `Detenido (${scanned}/${total}) en ${secs}s`;
    } else {
      els.scanProgressBar.style.width = "100%";
      els.scanStatusText.textContent = `Completado (${total} IPs) en ${secs}s`;
    }
    renderScanTable();
  });
}

// ============================================================================
// Wi-Fi Scanner Module (v1.2.0)
// ============================================================================
function showWifiFeedback(type, msg) {
  els.wifiFeedbackBanner.classList.remove(
    "hidden",
    "bg-rose-500/12",
    "border",
    "border-rose-500/30",
    "text-rose-200",
    "bg-emerald-500/12",
    "border-emerald-500/30",
    "text-emerald-200"
  );
  if (type === "success") {
    els.wifiFeedbackBanner.classList.add(
      "bg-emerald-500/12",
      "border",
      "border-emerald-500/30",
      "text-emerald-200"
    );
    els.wifiFeedbackIcon.innerHTML = `<i data-lucide="check-circle-2" class="w-3.5 h-3.5 text-emerald-400"></i>`;
  } else {
    els.wifiFeedbackBanner.classList.add(
      "bg-rose-500/12",
      "border",
      "border-rose-500/30",
      "text-rose-200"
    );
    els.wifiFeedbackIcon.innerHTML = `<i data-lucide="alert-circle" class="w-3.5 h-3.5 text-rose-400"></i>`;
  }
  els.wifiFeedbackText.textContent = msg;
  els.wifiFeedbackText.title = msg;
  renderIcons();
}

function clearWifiFeedback() {
  els.wifiFeedbackBanner.classList.add("hidden");
}

function syncWifiAutoRefreshTimer() {
  if (state.wifi.timerId) {
    clearInterval(state.wifi.timerId);
    state.wifi.timerId = null;
  }
  if (state.wifi.autoRefresh && state.activeTab === "wifi-scanner") {
    state.wifi.timerId = setInterval(() => {
      if (!state.wifi.scanning && state.activeTab === "wifi-scanner") {
        runWifiScan(true);
      }
    }, 5000);
  }
}

function updateWifiCongestionPanel() {
  const all = state.wifi.networks;
  const nets24 = all.filter((n) => n.band === "2.4 GHz" && n.channel >= 1 && n.channel <= 14);

  const exactCount = (ch) => nets24.filter((n) => n.channel === ch).length;
  const c1 = exactCount(1);
  const c6 = exactCount(6);
  const c11 = exactCount(11);

  const setBadgeColor = (el, count) => {
    el.textContent = String(count);
    el.className = `font-mono text-xs font-semibold ${
      count === 0
        ? "text-emerald-300"
        : count <= 2
          ? "text-teal-300"
          : count <= 5
            ? "text-amber-300"
            : "text-rose-300"
    }`;
  };

  setBadgeColor(els.wifiCh1Count, c1);
  setBadgeColor(els.wifiCh6Count, c6);
  setBadgeColor(els.wifiCh11Count, c11);

  // Recommend least congested non-overlapping 2.4 GHz channel (weighting direct + adjacent overlap)
  if (nets24.length === 0) {
    els.wifiBestChVal.textContent = state.wifi.hasRun ? "Canal 1, 6 u 11" : "—";
  } else {
    const scoreFor = (targetCh) =>
      nets24.reduce((acc, n) => {
        const dist = Math.abs(n.channel - targetCh);
        if (dist === 0) return acc + 1.0 + n.signalPercent / 100;
        if (dist <= 3) return acc + (0.6 - dist * 0.15) * (0.5 + n.signalPercent / 200);
        return acc;
      }, 0);

    const candidates = [1, 6, 11].map((ch) => ({ ch, score: scoreFor(ch) }));
    candidates.sort((a, b) => a.score - b.score);
    els.wifiBestChVal.textContent = `Canal ${candidates[0].ch}`;
  }

  els.wifiCountBadge.textContent = `${all.length} ${all.length === 1 ? "red" : "redes"}`;
}

function getFilteredWifiNetworks() {
  const q = state.wifi.filter.trim().toLowerCase();
  const band = state.wifi.bandFilter;
  return state.wifi.networks.filter((n) => {
    if (band !== "all" && n.band !== band) return false;
    if (!q) return true;
    return (
      (n.ssid || "<red oculta>").toLowerCase().includes(q) ||
      (n.bssid || "").toLowerCase().includes(q) ||
      (n.vendor || "").toLowerCase().includes(q) ||
      (n.security || "").toLowerCase().includes(q) ||
      String(n.channel || "").includes(q)
    );
  });
}

function renderWifiTable() {
  updateWifiCongestionPanel();
  const rows = getFilteredWifiNetworks();
  els.btnWifiExport.disabled = state.wifi.networks.length === 0;

  if (rows.length === 0) {
    els.wifiTableBody.innerHTML = "";
    els.wifiEmptyState.classList.remove("hidden");
    if (state.wifi.scanning) {
      els.wifiEmptyTitle.textContent = "Escaneando redes Wi-Fi cercanas...";
      els.wifiEmptySubtitle.textContent = "Consultando adaptador inalámbrico y resolviendo fabricantes OUI.";
    } else if (state.wifi.hasRun && state.wifi.networks.length > 0) {
      els.wifiEmptyTitle.textContent = "Sin redes que coincidan con el filtro seleccionado";
      els.wifiEmptySubtitle.textContent = "Probá cambiar la banda (Todas / 2.4 GHz / 5 GHz) o el texto de búsqueda.";
    } else if (state.wifi.hasRun) {
      els.wifiEmptyTitle.textContent = "No se detectaron redes Wi-Fi cercanas";
      els.wifiEmptySubtitle.textContent = "Verificá que el adaptador Wi-Fi esté encendido y con permisos de ubicación habilitados.";
    } else {
      els.wifiEmptyTitle.textContent = "Presioná Escanear para analizar las redes Wi-Fi cercanas";
      els.wifiEmptySubtitle.textContent =
        "Muestra potencia (%, dBm), banda 2.4/5 GHz, congestión de canales, seguridad, BSSID y fabricante (OUI).";
    }
    return;
  }

  els.wifiEmptyState.classList.add("hidden");

  const fragment = document.createDocumentFragment();
  for (const net of rows) {
    const tr = document.createElement("tr");
    tr.className = "hover:bg-slate-800/40 transition-colors";

    const isHidden = !net.ssid || net.ssid.trim() === "";
    const pct = net.signalPercent ?? 0;
    const barColor =
      pct >= 70
        ? "bg-emerald-400"
        : pct >= 45
          ? "bg-teal-400"
          : pct >= 25
            ? "bg-amber-400"
            : "bg-rose-400";
    const pctTextColor =
      pct >= 70
        ? "text-emerald-300"
        : pct >= 45
          ? "text-teal-300"
          : pct >= 25
            ? "text-amber-300"
            : "text-rose-300";

    const bandBadgeCls =
      net.band === "5 GHz"
        ? "bg-sky-500/15 text-sky-300 border border-sky-500/30"
        : net.band === "6 GHz"
          ? "bg-indigo-500/15 text-indigo-300 border border-indigo-500/30"
          : "bg-teal-500/15 text-teal-300 border border-teal-500/30";

    const secUpper = (net.security || "").toUpperCase();
    const secBadgeCls = secUpper.includes("WPA3")
      ? "bg-emerald-500/15 text-emerald-300 border border-emerald-500/30"
      : secUpper.includes("WPA2")
        ? "bg-teal-500/15 text-teal-300 border border-teal-500/30"
        : secUpper.includes("ABIERTA") || secUpper.includes("OPEN")
          ? "bg-rose-500/15 text-rose-300 border border-rose-500/30"
          : "bg-amber-500/15 text-amber-300 border border-amber-500/30";

    tr.innerHTML = `
      <td class="py-2 pl-4 pr-2 max-w-[180px] truncate" title="${escapeHtml(isHidden ? "<Red oculta>" : net.ssid)}">
        ${
          isHidden
            ? '<span class="italic text-slate-500">&lt;Red oculta&gt;</span>'
            : `<span class="font-semibold text-white">${escapeHtml(net.ssid)}</span>`
        }
      </td>
      <td class="py-2 px-2 whitespace-nowrap">
        <div class="flex items-center gap-2">
          <div class="w-14 h-1.5 rounded-full bg-[#08101E] border border-slate-800 overflow-hidden shrink-0">
            <div class="h-full ${barColor}" style="width: ${pct}%"></div>
          </div>
          <span class="font-mono text-[11px] font-semibold ${pctTextColor}">${pct}%</span>
          <span class="font-mono text-[10px] text-slate-500">${net.rssiDbm} dBm</span>
        </div>
      </td>
      <td class="py-2 px-2 whitespace-nowrap">
        <div class="inline-flex items-center gap-1.5">
          <span class="font-mono text-[11px] text-slate-200 font-medium">Ch ${net.channel || "—"}</span>
          <span class="port-badge ${bandBadgeCls}">${escapeHtml(net.band)}</span>
        </div>
      </td>
      <td class="py-2 px-2 whitespace-nowrap">
        <span class="port-badge ${secBadgeCls}">${escapeHtml(net.security || "—")}</span>
      </td>
      <td class="py-2 px-2 font-mono text-[11px] text-slate-300 whitespace-nowrap">
        ${net.bssid ? escapeHtml(net.bssid) : '<span class="text-slate-600">—</span>'}
      </td>
      <td class="py-2 px-2 max-w-[165px] truncate" title="${escapeHtml(net.vendor || "")}">
        ${
          net.vendor
            ? `<span class="text-slate-200">${escapeHtml(net.vendor)}</span>`
            : '<span class="text-slate-600">—</span>'
        }
      </td>
      <td class="py-2 pl-2 pr-4 text-right whitespace-nowrap">
        <div class="inline-flex items-center justify-end gap-1">
          ${
            !isHidden
              ? `<button type="button" class="row-action-btn" data-copy="${escapeHtml(net.ssid)}" title="Copiar SSID">
                   <i data-lucide="copy" class="w-3 h-3"></i>
                   <span>SSID</span>
                 </button>`
              : ""
          }
          ${
            net.bssid
              ? `<button type="button" class="row-action-btn" data-copy="${escapeHtml(net.bssid)}" title="Copiar BSSID">
                   <i data-lucide="copy" class="w-3 h-3"></i>
                   <span>MAC</span>
                 </button>`
              : ""
          }
        </div>
      </td>
    `;

    fragment.appendChild(tr);
  }

  els.wifiTableBody.innerHTML = "";
  els.wifiTableBody.appendChild(fragment);
  renderIcons();
}

async function runWifiScan(silent = false) {
  if (state.wifi.scanning) return;
  state.wifi.scanning = true;
  if (!silent) clearWifiFeedback();

  els.btnWifiScan.disabled = true;
  els.wifiScanIcon.classList.add("animate-spin");
  els.wifiScanLabel.textContent = "Escaneando...";
  if (!state.wifi.hasRun) renderWifiTable();

  try {
    const nets = await invoke("scan_wifi_networks");
    state.wifi.networks = Array.isArray(nets) ? nets : [];
    state.wifi.hasRun = true;
    renderWifiTable();
  } catch (err) {
    state.wifi.hasRun = true;
    showWifiFeedback("error", String(err));
    renderWifiTable();
  } finally {
    state.wifi.scanning = false;
    els.btnWifiScan.disabled = false;
    els.wifiScanIcon.classList.remove("animate-spin");
    els.wifiScanLabel.textContent = "Escanear";
  }
}

async function exportWifiCsv() {
  const rows = getFilteredWifiNetworks();
  if (rows.length === 0) return;

  const csvCell = (val) => {
    const str = String(val ?? "");
    if (/[",\n\r]/.test(str)) {
      return `"${str.replace(/"/g, '""')}"`;
    }
    return str;
  };

  const header = ["SSID", "Señal (%)", "RSSI (dBm)", "Canal", "Banda", "Seguridad", "BSSID", "Fabricante"];
  const lines = [header.join(",")];
  for (const n of rows) {
    lines.push(
      [
        csvCell(n.ssid || "<Red oculta>"),
        csvCell(n.signalPercent),
        csvCell(n.rssiDbm),
        csvCell(n.channel || ""),
        csvCell(n.band || ""),
        csvCell(n.security || ""),
        csvCell(n.bssid || ""),
        csvCell(n.vendor || ""),
      ].join(",")
    );
  }

  const now = new Date();
  const stamp = `${now.getFullYear()}${String(now.getMonth() + 1).padStart(2, "0")}${String(now.getDate()).padStart(2, "0")}-${String(now.getHours()).padStart(2, "0")}${String(now.getMinutes()).padStart(2, "0")}`;
  const filename = `wifi-scan-${stamp}.csv`;
  const content = lines.join("\r\n");

  clearWifiFeedback();
  els.btnWifiExport.disabled = true;
  try {
    const savedPath = await invoke("save_csv_file", { filename, content });
    if (savedPath) {
      showWifiFeedback("success", `CSV guardado en: ${savedPath}`);
    }
  } catch (err) {
    showWifiFeedback("error", `No se pudo exportar el CSV: ${err}`);
  } finally {
    els.btnWifiExport.disabled = state.wifi.networks.length === 0;
  }
}

function setupWifiScanner() {
  els.btnWifiScan.addEventListener("click", () => runWifiScan(false));

  els.wifiAutoRefresh.addEventListener("change", () => {
    state.wifi.autoRefresh = els.wifiAutoRefresh.checked;
    syncWifiAutoRefreshTimer();
  });

  els.wifiBandBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      state.wifi.bandFilter = btn.dataset.wifiBand || "all";
      els.wifiBandBtns.forEach((b) => b.classList.toggle("active", b === btn));
      renderWifiTable();
    });
  });

  els.wifiFilter.addEventListener("input", () => {
    state.wifi.filter = els.wifiFilter.value;
    renderWifiTable();
  });

  els.btnWifiExport.addEventListener("click", exportWifiCsv);

  els.wifiTableBody.addEventListener("click", async (e) => {
    const copyBtn = e.target.closest("[data-copy]");
    if (!copyBtn) return;
    const val = copyBtn.getAttribute("data-copy");
    try {
      await navigator.clipboard.writeText(val);
      const origHtml = copyBtn.innerHTML;
      copyBtn.innerHTML = `<i data-lucide="check" class="w-3 h-3 text-emerald-400"></i><span>OK</span>`;
      renderIcons();
      setTimeout(() => {
        copyBtn.innerHTML = origHtml;
        renderIcons();
      }, 1200);
    } catch {
      showWifiFeedback("error", "No se pudo copiar al portapapeles.");
    }
  });
}

// ============================================================================
// Bootstrap
// ============================================================================
async function init() {
  renderIcons();
  setupTabs();
  setupOctetInputs();
  setupControls();
  await setupScanner();
  setupWifiScanner();

  try {
    state.platform = await invoke("get_platform_info");
  } catch {
    state.platform = "";
  }

  // Load adapters and public IP concurrently (non-blocking)
  loadAdapters(false);
  loadPublicIp();
}

init();
