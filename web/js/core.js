(() => {
  const state = {
    projectRoot: "",
    projectName: "",
    defaultBaseUrl: "http://localhost:8080",
    endpoints: [],
    webModules: [],
    detectedModuleBaseUrls: {},
    groupMode: "module_ctrl",
    expandedModules: new Set(),
    expandedControllers: new Set(),
    selectedEndpointId: null,
    searchText: "",
    methodFilter: "ALL",
    environments: [
      { id: "auto", name: "自动探测 (项目配置)", baseUrl: "", activeModule: "", moduleBaseUrls: {}, hiddenModules: [], customPrefixes: [], variables: [] },
      { id: "local", name: "Local (8080)", baseUrl: "http://localhost:8080", activeModule: "", moduleBaseUrls: {}, hiddenModules: [], customPrefixes: [], variables: [] },
    ],
    activeEnvId: "auto",
    editingEnvId: "auto",
    globalVars: [],
    globalHeaders: [],
    requestSettings: {
      saveHistory: true,
      enablePreScript: false,
      preScript: "",
      enablePostScript: false,
      postScript: "",
      timeoutMs: 0,
      downloadDir: "",
      dateFormat: "timestamp(ms)",
      userAgent: "",
      multilineCurl: false,
      compactCurlJson: false,
    },
    headers: [{ key: "Content-Type", value: "application/json", enabled: true }],
    params: [],
    bodyType: "json",
    bodyText: "",
    history: [],
    lastResponse: null,
    respViewMode: "body",
    seq: 0,
    contextTarget: null,
    syncConfig: {
      platform: "apifox",
      serverUrl: "https://api.apifox.com",
      projectId: "",
      token: "",
      endpointOverwriteBehavior: "AUTO_MERGE",
      folderName: "",
      yapiMerge: "mergin",
    },
  };

  const el = (id) => document.getElementById(id);

  function post(payload) {
    window.openidea.postMessage(JSON.stringify(payload));
  }

  function persistState() {
    if (!state.projectRoot) return;
    post({
      op: "saveState",
      projectRoot: state.projectRoot,
      state: {
        schemaVersion: 4,
        environments: state.environments,
        activeEnvId: state.activeEnvId,
        groupMode: state.groupMode,
        history: state.history.slice(0, 40),
        syncConfig: state.syncConfig,
        globalVars: state.globalVars,
        globalHeaders: state.globalHeaders,
        requestSettings: state.requestSettings,
      },
    });
  }

  let toastTimer = null;
  function showToast(msg) {
    const t = el("rb-toast");
    if (!t) return;
    t.textContent = msg;
    t.classList.remove("hidden");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => t.classList.add("hidden"), 3000);
  }

  function esc(s) {
    return String(s || "")
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function escAttr(s) {
    return esc(s).replace(/'/g, "&#39;");
  }

  function escapeReg(s) {
    return String(s).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function countEnabledKeyed(list) {
    return (list || []).filter((x) => x.enabled !== false && x.key && x.key.trim()).length;
  }

  function copyTextToClipboard(text, onOk, onErr) {
    if (!navigator.clipboard) {
      if (onErr) onErr();
      return;
    }
    navigator.clipboard.writeText(String(text || "")).then(onOk || (() => {}), onErr || (() => {}));
  }

  function readOpenFileText(onLoaded, onErr) {
    if (!window.openidea.openFile) return;
    Promise.resolve(window.openidea.openFile({}))
      .then((res) => {
        if (!res || !res.data) return;
        const text = typeof res.data === "string" ? res.data : new TextDecoder().decode(new Uint8Array(res.data));
        onLoaded(text, res.name || "");
      })
      .catch(onErr || (() => {}));
  }

  function addAndFocusRow(list, listId, renderFn, item) {
    list.push(item);
    renderFn();
    const lastRow = el(listId) && el(listId).lastElementChild;
    if (lastRow && lastRow.children[1]) lastRow.children[1].focus();
  }

  function formatDateSample(fmt) {
    const now = new Date();
    const pad = (n) => String(n).padStart(2, "0");
    const ymd = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
    const hms = `${pad(now.getHours())}:${pad(now.getMinutes())}:${pad(now.getSeconds())}`;
    switch (fmt) {
      case "timestamp(s)":
        return Math.floor(now.getTime() / 1000);
      case "yyyy-MM-dd HH:mm:ss":
        return `${ymd} ${hms}`;
      case "yyyy-MM-dd":
        return ymd;
      case "ISO-8601":
        return now.toISOString();
      case "timestamp(ms)":
      default:
        return now.getTime();
    }
  }

  function applyDateFormatToJson(raw) {
    const fmt = (state.requestSettings && state.requestSettings.dateFormat) || "timestamp(ms)";
    try {
      const parsed = JSON.parse(raw);
      const transform = (v) => {
        if (Array.isArray(v)) return v.map(transform);
        if (v && typeof v === "object") {
          const out = {};
          for (const [k, val] of Object.entries(v)) out[k] = transform(val);
          return out;
        }
        if (v === "2026-01-01T00:00:00" || v === "2026-01-01") {
          return formatDateSample(fmt);
        }
        return v;
      };
      return JSON.stringify(transform(parsed), null, 2);
    } catch (_) {
      return raw;
    }
  }

  function openSource(ep) {
    post({ op: "openLocation", path: ep.filePath, line: ep.line, column: ep.column });
  }

  const COMMON_HEADER_NAMES = [
    "Accept",
    "Accept-Charset",
    "Accept-Encoding",
    "Accept-Language",
    "Access-Control-Request-Headers",
    "Access-Control-Request-Method",
    "Authorization",
    "Cache-Control",
    "Connection",
    "Content-Encoding",
    "Content-Length",
    "Content-Type",
    "Cookie",
    "Date",
    "Host",
    "If-Match",
    "If-Modified-Since",
    "If-None-Match",
    "Origin",
    "Pragma",
    "Referer",
    "Tenant-Id",
    "Token",
    "User-Agent",
    "X-API-Key",
    "X-Forwarded-For",
    "X-Real-IP",
    "X-Request-Id",
    "X-Requested-With",
  ];

  const COMMON_HEADER_VALUES = {
    accept: ["application/json", "*/*", "text/plain", "text/html", "application/xml"],
    "content-type": [
      "application/json",
      "application/x-www-form-urlencoded",
      "multipart/form-data",
      "text/plain",
      "application/xml",
    ],
    "cache-control": ["no-cache", "no-store", "max-age=0", "public", "private"],
    connection: ["keep-alive", "close"],
    authorization: ["Bearer "],
  };

  let acMenuEl = null;
  let acOwnerInput = null;
  let acItems = [];
  let acActiveIdx = 0;
  let acOnSelect = null;

  function hideAutocompleteMenu() {
    if (acMenuEl) acMenuEl.classList.add("hidden");
    acOwnerInput = null;
    acItems = [];
    acActiveIdx = -1;
    acOnSelect = null;
  }

  function ensureAutocompleteMenu() {
    if (acMenuEl) return acMenuEl;
    acMenuEl = document.createElement("div");
    acMenuEl.className = "rb-autocomplete-menu hidden";
    document.body.appendChild(acMenuEl);
    window.addEventListener(
      "scroll",
      (e) => {
        if (acMenuEl && (e.target === acMenuEl || acMenuEl.contains(e.target))) return;
        hideAutocompleteMenu();
      },
      true
    );
    window.addEventListener("resize", hideAutocompleteMenu);
    return acMenuEl;
  }

  function renderAutocompleteMenu(inputEl, candidates, onPick) {
    const q = inputEl.value.trim().toLowerCase();
    const prefixMatches = [];
    const subMatches = [];
    for (const c of candidates) {
      const low = c.toLowerCase();
      if (!q || low.startsWith(q)) prefixMatches.push(c);
      else if (low.includes(q)) subMatches.push(c);
    }
    const matches = [...prefixMatches, ...subMatches];
    if (matches.length === 0 || (matches.length === 1 && matches[0].toLowerCase() === q)) {
      hideAutocompleteMenu();
      return;
    }

    const menu = ensureAutocompleteMenu();
    acOwnerInput = inputEl;
    acItems = matches;
    acActiveIdx = 0;
    acOnSelect = onPick;

    menu.innerHTML = "";
    acItems.forEach((txt, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "rb-autocomplete-item" + (idx === acActiveIdx ? " active" : "");
      btn.textContent = txt;
      btn.title = txt;
      btn.addEventListener("mousedown", (e) => {
        e.preventDefault();
        const cb = acOnSelect;
        hideAutocompleteMenu();
        if (cb) cb(txt);
      });
      menu.appendChild(btn);
    });

    const rect = inputEl.getBoundingClientRect();
    menu.style.width = `${Math.max(185, Math.min(320, rect.width + 40))}px`;
    menu.classList.remove("hidden");
    const mRect = menu.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom - 8;
    const top =
      spaceBelow >= Math.min(180, mRect.height) || rect.top < mRect.height + 12
        ? Math.min(window.innerHeight - mRect.height - 6, rect.bottom + 3)
        : Math.max(6, rect.top - mRect.height - 3);
    const left = Math.min(rect.left, Math.max(8, window.innerWidth - mRect.width - 8));
    menu.style.left = `${left}px`;
    menu.style.top = `${top}px`;

    inputEl._acSyncHighlight = () => {
      const children = menu.children;
      for (let i = 0; i < children.length; i += 1) {
        children[i].classList.toggle("active", i === acActiveIdx);
      }
      if (children[acActiveIdx]) {
        children[acActiveIdx].scrollIntoView({ block: "nearest" });
      }
    };
  }

  function attachAutocomplete(inputEl, getCandidates, onPick) {
    const show = () => renderAutocompleteMenu(inputEl, getCandidates(), onPick);
    inputEl.addEventListener("focus", show);
    inputEl.addEventListener("input", show);
    inputEl.addEventListener("blur", () => {
      if (acOwnerInput === inputEl) hideAutocompleteMenu();
    });
    inputEl.addEventListener("keydown", (e) => {
      if (acOwnerInput !== inputEl || !acMenuEl || acMenuEl.classList.contains("hidden") || acItems.length === 0) {
        return;
      }
      if (e.key === "ArrowDown") {
        e.preventDefault();
        acActiveIdx = (acActiveIdx + 1) % acItems.length;
        if (inputEl._acSyncHighlight) inputEl._acSyncHighlight();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        acActiveIdx = (acActiveIdx - 1 + acItems.length) % acItems.length;
        if (inputEl._acSyncHighlight) inputEl._acSyncHighlight();
      } else if (e.key === "Enter" && acActiveIdx >= 0 && acItems[acActiveIdx] !== undefined) {
        e.preventDefault();
        const chosen = acItems[acActiveIdx];
        const cb = acOnSelect;
        hideAutocompleteMenu();
        if (cb) cb(chosen);
      } else if (e.key === "Escape") {
        e.stopPropagation();
        hideAutocompleteMenu();
      }
    });
  }

  window.__RB = {
    state,
    el,
    post,
    persistState,
    showToast,
    esc,
    escAttr,
    escapeReg,
    countEnabledKeyed,
    copyTextToClipboard,
    readOpenFileText,
    addAndFocusRow,
    formatDateSample,
    applyDateFormatToJson,
    openSource,
    COMMON_HEADER_NAMES,
    COMMON_HEADER_VALUES,
    attachAutocomplete,
    hideAutocompleteMenu,
  };
})();
