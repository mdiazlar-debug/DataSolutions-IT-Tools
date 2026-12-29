import { invoke } from "@tauri-apps/api/core";
import {
  Activity,
  AlertCircle,
  AlertTriangle,
  Cable,
  CheckCircle2,
  Copy,
  EthernetPort,
  Info,
  Loader2,
  Network,
  Radar,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Wifi,
  Zap,
  createIcons,
} from "lucide";

const APP_ICONS = {
  Activity,
  AlertCircle,
  AlertTriangle,
  Cable,
  CheckCircle2,
  Copy,
  EthernetPort,
  Info,
  Loader2,
  Network,
  Radar,
  RefreshCw,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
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
      els.tabBtns.forEach((b) => b.classList.toggle("active", b === btn));
      els.tabPanels.forEach((p) => {
        p.classList.toggle("hidden", p.id !== `panel-${target}`);
      });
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
      "=== Diagnóstico de Red — DataSolutions IT Tools v1.0.0 ===",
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
// Bootstrap
// ============================================================================
async function init() {
  renderIcons();
  setupTabs();
  setupOctetInputs();
  setupControls();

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
