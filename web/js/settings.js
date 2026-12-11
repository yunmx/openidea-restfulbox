(() => {
  const RB = window.__RB;
  const {
    state,
    el,
    post,
    persistState,
    showToast,
    esc,
    escAttr,
    countEnabledKeyed,
    readOpenFileText,
    addAndFocusRow,
    COMMON_HEADER_VALUES,
  } = RB;

  let settingsSnapshot = null;
  let envModuleFilter = "";

  function normalizeEnvs(list) {
    return (list || []).map((e) => ({
      id: e.id || `env_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
      name: e.name || "环境",
      baseUrl: e.baseUrl || "",
      activeModule: e.activeModule || "",
      moduleBaseUrls: e.moduleBaseUrls && typeof e.moduleBaseUrls === "object" ? { ...e.moduleBaseUrls } : {},
      hiddenModules: Array.isArray(e.hiddenModules) ? [...e.hiddenModules] : [],
      customPrefixes: Array.isArray(e.customPrefixes)
        ? e.customPrefixes.map((c) => ({
            id: c.id || `pfx_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
            name: c.name || "",
            url: c.url || "",
          }))
        : [],
      variables: Array.isArray(e.variables)
        ? e.variables.map((v) => ({
            key: v.key || "",
            value: v.value || "",
            localValue: v.localValue || "",
            description: v.description || "",
            enabled: v.enabled !== false,
          }))
        : [],
    }));
  }

  function activeEnvironment() {
    return state.environments.find((e) => e.id === state.activeEnvId) || null;
  }

  function resolveModuleUrl(env, modKey) {
    if (env) {
      if (Array.isArray(env.customPrefixes)) {
        const custom = env.customPrefixes.find((c) => c.id === modKey || (c.name && c.name === modKey));
        if (custom && custom.url && custom.url.trim()) {
          return custom.url.trim().replace(/\/+$/, "");
        }
      }
      if (env.moduleBaseUrls && env.moduleBaseUrls[modKey] && env.moduleBaseUrls[modKey].trim()) {
        return env.moduleBaseUrls[modKey].trim().replace(/\/+$/, "");
      }
    }
    if (state.detectedModuleBaseUrls && state.detectedModuleBaseUrls[modKey]) {
      return String(state.detectedModuleBaseUrls[modKey]).trim().replace(/\/+$/, "");
    }
    return "";
  }

  function resolveModuleDisplayName(env, modKey) {
    if (env && Array.isArray(env.customPrefixes)) {
      const custom = env.customPrefixes.find((c) => c.id === modKey);
      if (custom) return custom.name || "自定义前置";
    }
    return modKey;
  }

  function currentBaseUrl(ep) {
    const env = activeEnvironment();
    if (env) {
      if (env.activeModule) {
        const picked = resolveModuleUrl(env, env.activeModule);
        if (picked) return picked;
      } else if (ep && ep.module) {
        const perMod = resolveModuleUrl(env, ep.module);
        if (perMod && (env.id === "auto" || (env.moduleBaseUrls && env.moduleBaseUrls[ep.module]))) {
          return perMod;
        }
      }
      if (env.baseUrl && env.baseUrl.trim()) {
        return env.baseUrl.trim().replace(/\/+$/, "");
      }
      if (ep && ep.module) {
        const detected = resolveModuleUrl(env, ep.module);
        if (detected) return detected;
      }
    }
    if (ep && ep.baseUrl) {
      return ep.baseUrl.replace(/\/+$/, "");
    }
    return (state.defaultBaseUrl || "http://localhost:8080").replace(/\/+$/, "");
  }

  function renderEnvs() {
    const sel = el("env-select");
    sel.innerHTML = "";
    for (const env of state.environments) {
      const opt = document.createElement("option");
      opt.value = env.id;
      if (env.activeModule) {
        const modUrl = resolveModuleUrl(env, env.activeModule) || env.baseUrl || "";
        const modLabel = resolveModuleDisplayName(env, env.activeModule);
        opt.textContent = modUrl ? `${env.name} (${modLabel}: ${modUrl})` : `${env.name} (${modLabel})`;
      } else {
        opt.textContent = env.baseUrl ? `${env.name} (${env.baseUrl})` : env.name;
      }
      sel.appendChild(opt);
    }
    sel.value = state.activeEnvId;
  }

  function collectEffectiveVariables(ep) {
    const vars = {};
    const applyList = (list) => {
      for (const v of list || []) {
        if (v.enabled !== false && v.key && v.key.trim()) {
          const val = v.localValue && v.localValue.trim() ? v.localValue : v.value || "";
          vars[v.key.trim()] = val;
        }
      }
    };
    applyList(state.globalVars);
    const env = activeEnvironment();
    if (env) applyList(env.variables);
    if (!Object.prototype.hasOwnProperty.call(vars, "baseUrl")) {
      vars.baseUrl = currentBaseUrl(ep);
    }
    return vars;
  }

  function interpolateVars(input, vars) {
    if (typeof input !== "string") return input;
    const hasPlain = input.includes("{{");
    const hasEncoded = /%7B%7B/i.test(input);
    if (!hasPlain && !hasEncoded) return input;
    return input.replace(/(\{\{|%7B%7B)\s*([^{}%]+?)\s*(\}\}|%7D%7D)/gi, (full, open, rawName) => {
      const name = rawName.trim();
      let resolved;
      if (name === "$timestamp") resolved = String(Math.floor(Date.now() / 1000));
      else if (name === "$timestampMs") resolved = String(Date.now());
      else if (name === "$isoTimestamp") resolved = new Date().toISOString();
      else if (name === "$randomInt") resolved = String(Math.floor(Math.random() * 1000));
      else if (Object.prototype.hasOwnProperty.call(vars, name)) resolved = String(vars[name]);
      else return full;
      return open.startsWith("%") ? encodeURIComponent(resolved) : resolved;
    });
  }

  function setActiveEnvVar(key, val) {
    if (!key || !String(key).trim()) return;
    const k = String(key).trim();
    const env = activeEnvironment();
    const targetList = env ? env.variables : state.globalVars;
    const existing = targetList.find((v) => v.key && v.key.trim() === k);
    if (existing) {
      existing.localValue = String(val ?? "");
      existing.enabled = true;
    } else {
      targetList.push({ key: k, value: String(val ?? ""), localValue: String(val ?? ""), description: "", enabled: true });
    }
    persistState();
  }

  function headerValueCandidates(headerKey) {
    const k = String(headerKey || "").trim().toLowerCase();
    const base = COMMON_HEADER_VALUES[k] ? [...COMMON_HEADER_VALUES[k]] : [];
    const vars = [];
    for (const v of state.globalVars || []) {
      if (v.enabled !== false && v.key && v.key.trim()) vars.push(`{{${v.key.trim()}}}`);
    }
    const env = activeEnvironment();
    for (const v of (env && env.variables) || []) {
      if (v.enabled !== false && v.key && v.key.trim()) {
        const ref = `{{${v.key.trim()}}}`;
        if (!vars.includes(ref)) vars.push(ref);
      }
    }
    if (k === "authorization") {
      for (const r of vars) base.push(`Bearer ${r}`);
    }
    for (const r of vars) {
      if (!base.includes(r)) base.push(r);
    }
    return base;
  }

  function switchSettingsTab(tabName) {
    document.querySelectorAll(".rb-seg-tab").forEach((b) => {
      b.classList.toggle("active", b.dataset.cfgTab === tabName);
    });
    document.querySelectorAll(".rb-cfg-panel").forEach((p) => {
      p.classList.toggle("active", p.id === `cfg-panel-${tabName}`);
    });
  }

  function updateGlobalHeadersBadge() {
    const badge = el("cfg-global-hdr-count");
    if (badge) badge.textContent = String(countEnabledKeyed(state.globalHeaders));
  }

  function renderGlobalHeadersRows() {
    RB.renderKvList("global-headers-list", state.globalHeaders, "globalHeaders");
  }

  function captureSettingsSnapshot() {
    return JSON.stringify({
      environments: state.environments,
      activeEnvId: state.activeEnvId,
      globalVars: state.globalVars,
      globalHeaders: state.globalHeaders,
      requestSettings: state.requestSettings,
    });
  }

  function populateSettingsFields() {
    const cfg = state.requestSettings || {};
    el("cfg-project-name").textContent = state.projectName || "project";
    el("cfg-save-history").checked = cfg.saveHistory !== false;
    el("cfg-enable-pre").checked = !!cfg.enablePreScript;
    el("cfg-pre-script").value = cfg.preScript || "";
    el("cfg-enable-post").checked = !!cfg.enablePostScript;
    el("cfg-post-script").value = cfg.postScript || "";
    el("cfg-timeout-ms").value = String(Number(cfg.timeoutMs) || 0);
    el("cfg-download-dir").value = cfg.downloadDir || "";
    el("cfg-date-format").value = cfg.dateFormat || "timestamp(ms)";
    el("cfg-user-agent").value = cfg.userAgent || "";
    el("cfg-multiline-curl").checked = !!cfg.multilineCurl;
    el("cfg-compact-curl-json").checked = !!cfg.compactCurlJson;
    renderEnvEditorRows();
    renderGlobalHeadersRows();
  }

  function collectSettingsFields() {
    state.requestSettings = {
      saveHistory: el("cfg-save-history").checked,
      enablePreScript: el("cfg-enable-pre").checked,
      preScript: el("cfg-pre-script").value,
      enablePostScript: el("cfg-enable-post").checked,
      postScript: el("cfg-post-script").value,
      timeoutMs: Math.max(0, parseInt(el("cfg-timeout-ms").value || "0", 10) || 0),
      downloadDir: el("cfg-download-dir").value.trim(),
      dateFormat: el("cfg-date-format").value || "timestamp(ms)",
      userAgent: el("cfg-user-agent").value.trim(),
      multilineCurl: el("cfg-multiline-curl").checked,
      compactCurlJson: el("cfg-compact-curl-json").checked,
    };
  }

  function openSettingsModal(initialTab = "request") {
    settingsSnapshot = captureSettingsSnapshot();
    if (!state.editingEnvId) {
      state.editingEnvId = state.activeEnvId || "auto";
    }
    populateSettingsFields();
    switchSettingsTab(initialTab);
    el("settings-modal").classList.remove("hidden");
  }

  function closeSettingsModal(restoreDraft) {
    if (restoreDraft && settingsSnapshot) {
      try {
        const snap = JSON.parse(settingsSnapshot);
        state.environments = normalizeEnvs(snap.environments || state.environments);
        state.activeEnvId = snap.activeEnvId || "auto";
        state.globalVars = snap.globalVars || [];
        state.globalHeaders = snap.globalHeaders || [];
        state.requestSettings = snap.requestSettings || state.requestSettings;
      } catch (_) {}
    }
    settingsSnapshot = null;
    el("settings-modal").classList.add("hidden");
  }

  function webModuleNames() {
    if (Array.isArray(state.webModules) && state.webModules.length > 0) {
      return [...state.webModules].sort((a, b) => a.localeCompare(b));
    }
    const set = new Set();
    for (const ep of state.endpoints || []) {
      if (ep.module && ep.module.trim()) set.add(ep.module.trim());
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }

  function renderVarsTable(container, list, onCountChange) {
    const sec = document.createElement("div");
    sec.className = "rb-env-section";
    sec.innerHTML = `
      <div class="rb-env-sec-bar">
        <span class="rb-form-label">变量列表 (${list.length})</span>
        <button class="rb-btn-link" type="button">+ 添加变量</button>
      </div>
      <div class="rb-env-table">
        <div class="rb-env-table-head rb-cols-vars">
          <span>启用</span>
          <span>变量名</span>
          <span>远程值 (共享)</span>
          <span>本地值 (优先)</span>
          <span></span>
        </div>
        <div class="rb-env-table-body"></div>
      </div>
    `;
    const addBtn = sec.querySelector(".rb-btn-link");
    const tbody = sec.querySelector(".rb-env-table-body");

    const drawRows = () => {
      tbody.innerHTML = "";
      if (list.length === 0) {
        const empty = document.createElement("div");
        empty.className = "rb-muted";
        empty.style.padding = "10px";
        empty.textContent = "暂无变量，点击右上角「+ 添加变量」（例如 auth、token），请求中用 {{变量名}} 引用";
        tbody.appendChild(empty);
      } else {
        list.forEach((v, idx) => {
          const row = document.createElement("div");
          row.className = "rb-env-table-row rb-cols-vars";
          row.innerHTML = `
            <input type="checkbox" ${v.enabled !== false ? "checked" : ""} />
            <input type="text" value="${escAttr(v.key || "")}" placeholder="例如 auth" />
            <input type="text" value="${escAttr(v.value || "")}" placeholder="默认/远程值" />
            <input type="text" value="${escAttr(v.localValue || "")}" placeholder="本地覆盖值（可选）" />
            <button class="rb-icon-btn" type="button" title="删除">×</button>
          `;
          const [chk, kIn, rIn, lIn, del] = row.children;
          chk.addEventListener("change", () => {
            v.enabled = chk.checked;
            if (onCountChange) onCountChange();
          });
          kIn.addEventListener("input", () => {
            v.key = kIn.value;
            if (onCountChange) onCountChange();
          });
          rIn.addEventListener("input", () => (v.value = rIn.value));
          lIn.addEventListener("input", () => (v.localValue = lIn.value));
          del.addEventListener("click", () => {
            list.splice(idx, 1);
            drawRows();
            if (onCountChange) onCountChange();
          });
          tbody.appendChild(row);
        });
      }
      sec.querySelector(".rb-form-label").textContent = `变量列表 (${list.length})`;
    };

    addBtn.addEventListener("click", () => {
      list.push({ key: "", value: "", localValue: "", description: "", enabled: true });
      drawRows();
      if (onCountChange) onCountChange();
    });
    drawRows();
    container.appendChild(sec);
  }

  function renderEnvEditorRows() {
    const sidebarList = el("env-sidebar-list");
    const detailPane = el("env-detail-pane");
    const globalBtn = el("btn-select-global-vars");
    if (!sidebarList || !detailPane || !globalBtn) return;

    el("cfg-global-var-count").textContent = String(countEnabledKeyed(state.globalVars));
    globalBtn.classList.toggle("selected", state.editingEnvId === "__global__");

    sidebarList.innerHTML = "";
    state.environments.forEach((env) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "rb-env-side-item" + (state.editingEnvId === env.id ? " selected" : "");
      const initial = (env.name || "环").trim().slice(0, 1);
      const isAct = state.activeEnvId === env.id;
      btn.innerHTML = `
        <span class="rb-env-badge">${esc(initial)}</span>
        <span class="rb-env-side-name">${esc(env.name)}</span>
        ${isAct ? '<span class="rb-env-active-dot" title="当前激活环境"></span>' : ""}
      `;
      btn.addEventListener("click", () => {
        state.editingEnvId = env.id;
        renderEnvEditorRows();
      });
      sidebarList.appendChild(btn);
    });

    detailPane.innerHTML = "";
    if (state.editingEnvId === "__global__") {
      const head = document.createElement("div");
      head.className = "rb-env-detail-head";
      head.innerHTML = `
        <span class="rb-form-label">全局变量</span>
        <span class="rb-muted">所有环境共享（同名变量将被当前环境的变量覆盖）</span>
      `;
      detailPane.appendChild(head);
      renderVarsTable(detailPane, state.globalVars, () => {
        el("cfg-global-var-count").textContent = String(countEnabledKeyed(state.globalVars));
      });
      return;
    }

    let env = state.environments.find((e) => e.id === state.editingEnvId);
    if (!env) {
      env = state.environments[0];
      state.editingEnvId = env ? env.id : "__global__";
    }
    if (!env) return;
    if (!env.moduleBaseUrls || typeof env.moduleBaseUrls !== "object") env.moduleBaseUrls = {};
    if (!Array.isArray(env.hiddenModules)) env.hiddenModules = [];
    if (!Array.isArray(env.customPrefixes)) env.customPrefixes = [];
    if (!Array.isArray(env.variables)) env.variables = [];

    const isAuto = env.id === "auto";
    const isActive = state.activeEnvId === env.id;
    const head = document.createElement("div");
    head.className = "rb-env-detail-head";
    head.innerHTML = `
      <input id="env-detail-name" class="rb-input-text" type="text" value="${escAttr(env.name)}" ${isAuto ? "disabled" : ""} placeholder="环境名称" />
      <button id="btn-env-set-active" class="${isActive ? "rb-send-btn" : "rb-btn-sm"}" type="button">${isActive ? "✓ 当前环境" : "设为当前"}</button>
      <button id="btn-env-copy" class="rb-btn-sm" type="button">复制</button>
      <button id="btn-env-del" class="rb-btn-sm" type="button" ${isAuto ? "disabled" : ""}>删除</button>
    `;
    detailPane.appendChild(head);

    const nameIn = head.querySelector("#env-detail-name");
    nameIn.addEventListener("input", () => {
      env.name = nameIn.value;
      const sideName = sidebarList.querySelector(".rb-env-side-item.selected .rb-env-side-name");
      if (sideName) sideName.textContent = env.name || "未命名";
    });
    head.querySelector("#btn-env-set-active").addEventListener("click", () => {
      state.activeEnvId = env.id;
      renderEnvEditorRows();
    });
    head.querySelector("#btn-env-copy").addEventListener("click", () => {
      const cloned = JSON.parse(JSON.stringify(env));
      cloned.id = `env_${Date.now()}`;
      cloned.name = `${env.name} (副本)`;
      state.environments.push(cloned);
      state.editingEnvId = cloned.id;
      renderEnvEditorRows();
    });
    head.querySelector("#btn-env-del").addEventListener("click", () => {
      if (isAuto) return;
      const idx = state.environments.findIndex((x) => x.id === env.id);
      if (idx >= 0) {
        state.environments.splice(idx, 1);
        if (state.activeEnvId === env.id) state.activeEnvId = "auto";
        state.editingEnvId = state.environments[0] ? state.environments[0].id : "__global__";
        renderEnvEditorRows();
      }
    });

    const prefixSec = document.createElement("div");
    prefixSec.className = "rb-env-section";
    prefixSec.innerHTML = `
      <div class="rb-env-sec-bar">
        <span class="rb-form-label">前置 URL ${isAuto ? '<span class="rb-default-tag">仅自动探测 Web 项目</span>' : ""}</span>
        <div class="rb-inline-field" style="gap: 6px;">
          <input id="env-mod-filter" class="rb-input-text" style="max-width: 140px; min-width: 100px; height: 22px;" type="text" value="${escAttr(envModuleFilter)}" placeholder="筛选模块..." />
          <button id="btn-reset-hidden-mods" class="rb-btn-link hidden" type="button" title="恢复已移除的自动探测模块">恢复默认</button>
          <button id="btn-add-prefix-row" class="rb-btn-link" type="button">+ 添加前置</button>
        </div>
      </div>
      <div class="rb-env-table">
        <div class="rb-env-table-head rb-cols-prefix">
          <span>启用</span>
          <span>模块 / 名称</span>
          <span>前置 URL</span>
          <span></span>
        </div>
        <div class="rb-env-table-body rb-prefix-body"></div>
      </div>
    `;
    const prefixBody = prefixSec.querySelector(".rb-env-table-body");
    const modFilterIn = prefixSec.querySelector("#env-mod-filter");
    const resetHiddenBtn = prefixSec.querySelector("#btn-reset-hidden-mods");
    const addPrefixBtn = prefixSec.querySelector("#btn-add-prefix-row");

    const drawPrefixRows = () => {
      const prevScroll = prefixBody.scrollTop;
      prefixBody.innerHTML = "";
      resetHiddenBtn.classList.toggle("hidden", !env.hiddenModules || env.hiddenModules.length === 0);

      const activeMod = env.activeModule || "";
      const defRow = document.createElement("div");
      defRow.className = "rb-env-table-row rb-cols-prefix" + (!activeMod ? " is-active-prefix" : "");
      defRow.innerHTML = `
        <input type="radio" name="env-active-mod" ${!activeMod ? "checked" : ""} title="使用默认前置（按模块自动匹配或默认地址）" />
        <span class="rb-mod-chip">默认前置 <span class="rb-default-tag">默认</span></span>
        <input type="text" value="${escAttr(env.baseUrl || "")}" placeholder="${isAuto ? "自动读取各 Web 项目 application.yml" : "http:// 或 https:// 起始的前置 URL"}" ${isAuto ? "disabled" : ""} />
        <span></span>
      `;
      const [defRadio, , defIn] = defRow.children;
      defRadio.addEventListener("change", () => {
        if (defRadio.checked) {
          env.activeModule = "";
          drawPrefixRows();
        }
      });
      defIn.addEventListener("input", () => (env.baseUrl = defIn.value));
      prefixBody.appendChild(defRow);

      const q = envModuleFilter.trim().toLowerCase();
      const hiddenSet = new Set(env.hiddenModules || []);
      const mods = Array.from(new Set([...webModuleNames(), ...Object.keys(env.moduleBaseUrls || {})])).sort();
      for (const m of mods) {
        if (hiddenSet.has(m)) continue;
        if (isAuto && Array.isArray(state.webModules) && state.webModules.length > 0 && !state.webModules.includes(m)) {
          continue;
        }
        if (q && !m.toLowerCase().includes(q)) continue;
        const detected = (state.detectedModuleBaseUrls && state.detectedModuleBaseUrls[m]) || "";
        const stored = env.moduleBaseUrls && env.moduleBaseUrls[m];
        const displayVal = stored !== undefined && stored !== "" ? stored : detected;
        const isPicked = activeMod === m;
        const mRow = document.createElement("div");
        mRow.className = "rb-env-table-row rb-cols-prefix" + (isPicked ? " is-active-prefix" : "");
        mRow.innerHTML = `
          <input type="radio" name="env-active-mod" ${isPicked ? "checked" : ""} title="选中后所有接口快速使用此模块 URL" />
          <span class="rb-mod-chip" title="${escAttr(m)}">${esc(m)}</span>
          <input type="text" value="${escAttr(displayVal)}" placeholder="可填写如 http://localhost:9201" />
          <button class="rb-icon-btn" type="button" title="移除此行">×</button>
        `;
        const [mRadio, , mIn, mDel] = mRow.children;
        mRadio.addEventListener("change", () => {
          if (mRadio.checked) {
            env.activeModule = m;
            if (!env.moduleBaseUrls[m] && mIn.value.trim()) {
              env.moduleBaseUrls[m] = mIn.value.trim();
            }
            drawPrefixRows();
          }
        });
        mIn.addEventListener("input", () => {
          const val = mIn.value.trim();
          if (val) env.moduleBaseUrls[m] = val;
          else delete env.moduleBaseUrls[m];
        });
        mDel.addEventListener("click", () => {
          if (!env.hiddenModules.includes(m)) env.hiddenModules.push(m);
          delete env.moduleBaseUrls[m];
          if (env.activeModule === m) env.activeModule = "";
          drawPrefixRows();
        });
        prefixBody.appendChild(mRow);
      }

      (env.customPrefixes || []).forEach((item, idx) => {
        if (q && !(item.name || "").toLowerCase().includes(q) && !(item.url || "").toLowerCase().includes(q)) {
          return;
        }
        const isPicked = activeMod === item.id;
        const cRow = document.createElement("div");
        cRow.className = "rb-env-table-row rb-cols-prefix" + (isPicked ? " is-active-prefix" : "");
        cRow.innerHTML = `
          <input type="radio" name="env-active-mod" ${isPicked ? "checked" : ""} title="选中后所有接口快速使用此前置 URL" />
          <input type="text" value="${escAttr(item.name || "")}" placeholder="名称/模块别名" />
          <input type="text" value="${escAttr(item.url || "")}" placeholder="http://localhost:8080" />
          <button class="rb-icon-btn" type="button" title="删除">×</button>
        `;
        const [cRadio, cNameIn, cUrlIn, cDel] = cRow.children;
        cRadio.addEventListener("change", () => {
          if (cRadio.checked) {
            env.activeModule = item.id;
            drawPrefixRows();
          }
        });
        cNameIn.addEventListener("input", () => (item.name = cNameIn.value));
        cUrlIn.addEventListener("input", () => (item.url = cUrlIn.value));
        cDel.addEventListener("click", () => {
          env.customPrefixes.splice(idx, 1);
          if (env.activeModule === item.id) env.activeModule = "";
          drawPrefixRows();
        });
        prefixBody.appendChild(cRow);
      });

      prefixBody.scrollTop = prevScroll;
    };

    modFilterIn.addEventListener("input", () => {
      envModuleFilter = modFilterIn.value;
      drawPrefixRows();
    });
    resetHiddenBtn.addEventListener("click", () => {
      env.hiddenModules = [];
      drawPrefixRows();
    });
    addPrefixBtn.addEventListener("click", () => {
      const nextIdx = (env.customPrefixes ? env.customPrefixes.length : 0) + 1;
      env.customPrefixes.push({
        id: `pfx_${Date.now()}_${Math.random().toString(16).slice(2, 6)}`,
        name: `自定义服务${nextIdx}`,
        url: env.baseUrl || state.defaultBaseUrl || "http://localhost:8080",
      });
      drawPrefixRows();
      prefixBody.scrollTop = prefixBody.scrollHeight;
    });
    drawPrefixRows();
    detailPane.appendChild(prefixSec);
    renderVarsTable(detailPane, env.variables, null);
  }

  el("env-select").addEventListener("change", (e) => {
    state.activeEnvId = e.target.value;
    persistState();
    const ep = state.endpoints.find((x) => x.id === state.selectedEndpointId);
    if (ep) RB.selectEndpoint(ep);
  });
  el("btn-settings").addEventListener("click", () => openSettingsModal("request"));
  el("btn-manage-env").addEventListener("click", () => openSettingsModal("envs"));
  document.querySelectorAll(".rb-seg-tab").forEach((b) =>
    b.addEventListener("click", () => switchSettingsTab(b.dataset.cfgTab))
  );
  el("btn-close-settings-modal").addEventListener("click", () => closeSettingsModal(true));
  el("btn-cancel-settings").addEventListener("click", () => closeSettingsModal(true));

  const applySettingsChanges = (closeAfter) => {
    collectSettingsFields();
    renderEnvs();
    persistState();
    settingsSnapshot = captureSettingsSnapshot();
    const ep = state.endpoints.find((x) => x.id === state.selectedEndpointId);
    if (ep) RB.selectEndpoint(ep);
    if (closeAfter) el("settings-modal").classList.add("hidden");
    showToast("请求设置已保存");
  };
  el("btn-apply-settings").addEventListener("click", () => applySettingsChanges(false));
  el("btn-save-settings").addEventListener("click", () => applySettingsChanges(true));
  el("btn-cfg-refresh").addEventListener("click", () => {
    post({ op: "refresh" });
    showToast("正在刷新接口与配置...");
  });
  el("btn-cfg-ide-settings").addEventListener("click", () => post({ op: "openSettings" }));
  el("btn-cfg-export").addEventListener("click", () => {
    collectSettingsFields();
    const data = JSON.stringify(
      {
        schema: "restfulbox-settings/v1",
        projectName: state.projectName,
        ...JSON.parse(captureSettingsSnapshot()),
      },
      null,
      2
    );
    Promise.resolve(
      window.openidea.saveFile({
        name: `${(state.projectName || "project").replace(/[^a-zA-Z0-9._-]/g, "_")}.restfulbox-settings.json`,
        data,
      })
    )
      .then((p) => {
        if (p) showToast("配置已导出");
      })
      .catch(() => {});
  });
  el("btn-cfg-import").addEventListener("click", () => {
    readOpenFileText(
      (text, name) => {
        const parsed = JSON.parse(text);
        if (Array.isArray(parsed.environments) && parsed.environments.length > 0) {
          state.environments = normalizeEnvs(parsed.environments);
        }
        if (parsed.activeEnvId) state.activeEnvId = parsed.activeEnvId;
        if (Array.isArray(parsed.globalVars)) state.globalVars = parsed.globalVars;
        if (Array.isArray(parsed.globalHeaders)) state.globalHeaders = parsed.globalHeaders;
        if (parsed.requestSettings && typeof parsed.requestSettings === "object") {
          state.requestSettings = { ...state.requestSettings, ...parsed.requestSettings };
        }
        populateSettingsFields();
        renderEnvs();
        persistState();
        showToast(`已导入配置: ${name}`);
      },
      (err) => showToast(`导入失败: ${err}`)
    );
  });

  const pickScriptInto = (inputId, enableId) => {
    readOpenFileText((text, name) => {
      el(inputId).value = text;
      el(enableId).checked = true;
      showToast(`已加载脚本: ${name}`);
    });
  };
  el("btn-pick-pre-script").addEventListener("click", () => pickScriptInto("cfg-pre-script", "cfg-enable-pre"));
  el("btn-pick-post-script").addEventListener("click", () => pickScriptInto("cfg-post-script", "cfg-enable-post"));
  el("btn-add-global-header").addEventListener("click", () =>
    addAndFocusRow(state.globalHeaders, "global-headers-list", renderGlobalHeadersRows, {
      key: "",
      value: "",
      description: "",
      enabled: true,
    })
  );
  el("btn-select-global-vars").addEventListener("click", () => {
    state.editingEnvId = "__global__";
    renderEnvEditorRows();
  });
  el("btn-add-env-row").addEventListener("click", () => {
    const newEnv = {
      id: `env_${Date.now()}`,
      name: "新环境",
      baseUrl: "http://localhost:8080",
      activeModule: "",
      moduleBaseUrls: {},
      hiddenModules: [],
      customPrefixes: [],
      variables: [],
    };
    state.environments.push(newEnv);
    state.editingEnvId = newEnv.id;
    renderEnvEditorRows();
  });

  Object.assign(RB, {
    normalizeEnvs,
    activeEnvironment,
    resolveModuleUrl,
    currentBaseUrl,
    renderEnvs,
    collectEffectiveVariables,
    interpolateVars,
    setActiveEnvVar,
    headerValueCandidates,
    updateGlobalHeadersBadge,
    openSettingsModal,
    closeSettingsModal,
  });
})();
