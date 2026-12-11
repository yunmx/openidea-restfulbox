(() => {
  const state = {
    projectRoot: "",
    projectName: "",
    defaultBaseUrl: "http://localhost:8080",
    endpoints: [],
    groupMode: "module_ctrl",
    expandedModules: new Set(),
    expandedControllers: new Set(),
    selectedEndpointId: null,
    searchText: "",
    methodFilter: "ALL",
    environments: [
      { id: "auto", name: "自动探测 (项目配置)", baseUrl: "" },
      { id: "local", name: "Local (8080)", baseUrl: "http://localhost:8080" },
    ],
    activeEnvId: "auto",
    headers: [{ key: "Content-Type", value: "application/json", enabled: true }],
    params: [],
    bodyType: "json",
    bodyText: "",
    history: [],
    lastResponse: null,
    respViewMode: "body",
    seq: 0,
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
        schemaVersion: 3,
        environments: state.environments,
        activeEnvId: state.activeEnvId,
        groupMode: state.groupMode,
        history: state.history.slice(0, 40),
      },
    });
  }

  function currentBaseUrl(ep) {
    const env = state.environments.find((e) => e.id === state.activeEnvId);
    if (env && env.baseUrl && env.baseUrl.trim()) {
      return env.baseUrl.trim().replace(/\/+$/, "");
    }
    if (ep && ep.baseUrl) {
      return ep.baseUrl.replace(/\/+$/, "");
    }
    return (state.defaultBaseUrl || "http://localhost:8080").replace(/\/+$/, "");
  }

  function filteredEndpoints() {
    const q = state.searchText.trim().toLowerCase();
    const mf = state.methodFilter;
    return state.endpoints.filter((ep) => {
      if (mf !== "ALL" && ep.httpMethod !== mf) return false;
      if (!q) return true;
      return (
        ep.path.toLowerCase().includes(q) ||
        ep.summary.toLowerCase().includes(q) ||
        (ep.controllerSummary || "").toLowerCase().includes(q) ||
        ep.controller.toLowerCase().includes(q) ||
        ep.methodName.toLowerCase().includes(q) ||
        ep.module.toLowerCase().includes(q)
      );
    });
  }

  function methodClass(m) {
    if (["GET", "POST", "PUT", "DELETE", "PATCH"].includes(m)) return `m-${m}`;
    return "m-OTHER";
  }

  function shortMethod(m) {
    if (m === "GET") return "G";
    if (m === "POST") return "P";
    if (m === "PUT") return "U";
    if (m === "DELETE") return "D";
    return m;
  }

  function renderTree() {
    const list = filteredEndpoints();
    const total = state.endpoints.length;
    el("tree-count-label").textContent =
      list.length === total ? `共 ${total} 个接口` : `筛选 ${list.length} / ${total} 个接口`;

    const container = el("tree-scroll");
    container.innerHTML = "";
    if (list.length === 0) {
      const empty = document.createElement("div");
      empty.className = "rb-muted";
      empty.style.padding = "12px";
      empty.textContent = total === 0 ? "未扫描到 Spring MVC / Feign / JAX-RS 接口" : "无匹配接口";
      container.appendChild(empty);
      return;
    }

    const byModule = new Map();
    for (const ep of list) {
      if (!byModule.has(ep.module)) byModule.set(ep.module, []);
      byModule.get(ep.module).push(ep);
    }

    const searching = state.searchText.trim().length > 0 || state.methodFilter !== "ALL";
    const singleModule = byModule.size <= 1;

    if (state.groupMode === "ctrl" || (state.groupMode === "module_ctrl" && singleModule)) {
      renderControllerGroups(container, list, searching, "");
      return;
    }

    for (const [modName, modEps] of byModule.entries()) {
      const modOpen = searching || state.expandedModules.has(modName);
      const modRow = document.createElement("div");
      modRow.className = "rb-tree-node";
      modRow.innerHTML = `<span class="rb-caret">${modOpen ? "▾" : "▸"}</span><span class="rb-mod-label">${esc(modName)}</span><span class="rb-count-pill">${modEps.length}</span>`;
      modRow.addEventListener("click", () => {
        if (state.expandedModules.has(modName)) state.expandedModules.delete(modName);
        else state.expandedModules.add(modName);
        renderTree();
      });
      container.appendChild(modRow);

      if (!modOpen) continue;

      if (state.groupMode === "module_ctrl") {
        renderControllerGroups(container, modEps, searching, modName);
      } else {
        for (const ep of modEps) container.appendChild(renderEndpointRow(ep, 22));
      }
    }
  }

  function renderControllerGroups(container, eps, searching, modPrefix) {
    const byCtrl = new Map();
    for (const ep of eps) {
      const ctrlGroupKey = `${ep.controller}::${ep.relPath}`;
      if (!byCtrl.has(ctrlGroupKey)) byCtrl.set(ctrlGroupKey, []);
      byCtrl.get(ctrlGroupKey).push(ep);
    }
    const sortedCtrls = Array.from(byCtrl.entries()).sort((a, b) => {
      const la = a[1][0].controllerSummary || a[1][0].controller;
      const lb = b[1][0].controllerSummary || b[1][0].controller;
      return la.localeCompare(lb, "zh-CN");
    });
    const baseIndent = modPrefix ? 20 : 8;
    const epIndent = modPrefix ? 36 : 24;
    for (const [ctrlKeyRaw, ctrlEps] of sortedCtrls) {
      const ctrlKey = `${ctrlEps[0].module}::${ctrlKeyRaw}`;
      const ctrlOpen = searching || state.expandedControllers.has(ctrlKey);
      const ctrlRow = document.createElement("div");
      ctrlRow.className = "rb-tree-node";
      ctrlRow.style.paddingLeft = `${baseIndent}px`;
      const first = ctrlEps[0];
      const ctrlTitle = first.controllerSummary || first.controller;
      ctrlRow.title = first.controllerSummary
        ? `${first.controllerSummary} (${first.controller} · ${first.module})`
        : `${first.controller} (${first.module})`;
      ctrlRow.innerHTML = `<span class="rb-caret">${ctrlOpen ? "▾" : "▸"}</span><span class="rb-folder-icon">📁</span><span class="rb-ctrl-label">${esc(ctrlTitle)}</span><span class="rb-count-pill">${ctrlEps.length}</span>`;
      ctrlRow.addEventListener("click", () => {
        if (state.expandedControllers.has(ctrlKey)) state.expandedControllers.delete(ctrlKey);
        else state.expandedControllers.add(ctrlKey);
        renderTree();
      });
      container.appendChild(ctrlRow);
      if (ctrlOpen) {
        for (const ep of ctrlEps) container.appendChild(renderEndpointRow(ep, epIndent));
      }
    }
  }

  function renderEndpointRow(ep, indentPx) {
    const row = document.createElement("div");
    row.className = "rb-tree-node" + (state.selectedEndpointId === ep.id ? " selected" : "");
    row.dataset.epId = ep.id;
    row.style.paddingLeft = `${indentPx}px`;
    const tip = ep.summary ? `${ep.httpMethod} ${ep.path}\n${ep.summary}\n${ep.relPath}:${ep.line + 1}` : `${ep.httpMethod} ${ep.path}\n${ep.relPath}:${ep.line + 1}`;
    row.title = tip;
    row.innerHTML = `
      <span class="rb-method-tag ${methodClass(ep.httpMethod)}">${esc(shortMethod(ep.httpMethod))}</span>
      ${ep.summary ? `<span class="rb-ep-summary-lead">${esc(ep.summary)}</span>` : ""}
      <span class="rb-ep-path">${esc(ep.path)}</span>
      <button class="rb-jump-btn" title="跳转到源码">↗</button>
    `;
    row.addEventListener("click", (e) => {
      if (e.target.classList.contains("rb-jump-btn")) {
        e.stopPropagation();
        openSource(ep);
        return;
      }
      selectEndpoint(ep);
    });
    row.addEventListener("dblclick", () => openSource(ep));
    return row;
  }

  function openSource(ep) {
    post({ op: "openLocation", path: ep.filePath, line: ep.line, column: ep.column });
  }

  function selectEndpoint(ep, revealInTree = false) {
    state.selectedEndpointId = ep.id;
    state.expandedModules.add(ep.module);
    state.expandedControllers.add(`${ep.module}::${ep.controller}::${ep.relPath}`);

    if (revealInTree) {
      const visible = filteredEndpoints();
      if (!visible.some((x) => x.id === ep.id)) {
        state.searchText = "";
        el("search-input").value = "";
        el("btn-clear-search").classList.add("hidden");
        state.methodFilter = "ALL";
        el("method-filter").value = "ALL";
      }
    }

    el("req-method").value = ep.httpMethod || "GET";
    let resolvedPath = ep.path || "/";
    for (const pp of ep.pathParams || []) {
      const val = pp.value || "1";
      resolvedPath = resolvedPath.replace(new RegExp(`\\{${escapeReg(pp.key)}\\}`, "g"), encodeURIComponent(val));
    }

    state.params = (ep.queryParams || []).map((p) => ({ ...p }));
    const base = currentBaseUrl(ep);
    el("req-url").value = buildUrlWithParams(base + resolvedPath, state.params);

    const hdrs = [];
    if (ep.contentType) {
      hdrs.push({ key: "Content-Type", value: ep.contentType, enabled: true });
    }
    for (const h of ep.headers || []) hdrs.push({ ...h });
    state.headers = hdrs;

    if (ep.bodyJson) {
      state.bodyType = "json";
      state.bodyText = ep.bodyJson;
    } else if (["POST", "PUT", "PATCH"].includes(ep.httpMethod)) {
      state.bodyType = "json";
      state.bodyText = "{}";
    } else {
      state.bodyType = "none";
      state.bodyText = "";
    }
    el("body-type").value = state.bodyType;
    el("req-body").value = state.bodyText;

    el("selected-ep-hint").textContent = `${ep.controller}#${ep.methodName}`;
    renderKvList("headers-list", state.headers, "headers");
    renderKvList("params-list", state.params, "params");
    renderInfoTab(ep);
    renderTree();
    if (revealInTree) {
      const targetRow = Array.from(el("tree-scroll").children).find((n) => n.dataset && n.dataset.epId === ep.id);
      if (targetRow) targetRow.scrollIntoView({ block: "nearest", behavior: "smooth" });
    }
  }

  function renderInfoTab(ep) {
    if (!ep) {
      el("info-content").textContent = "在上方接口树中选择一个接口查看详情。";
      return;
    }
    el("info-content").innerHTML = `
      <div class="rb-info-row"><span class="rb-info-k">模块：</span><b>${esc(ep.module)}</b></div>
      <div class="rb-info-row"><span class="rb-info-k">控制器：</span>${esc(ep.controller)} ${ep.controllerSummary ? `(${esc(ep.controllerSummary)})` : ""}</div>
      <div class="rb-info-row"><span class="rb-info-k">方法名：</span><code>${esc(ep.methodName)}</code></div>
      <div class="rb-info-row"><span class="rb-info-k">框架：</span>${esc(ep.framework)}</div>
      <div class="rb-info-row"><span class="rb-info-k">注释说明：</span>${esc(ep.summary || "无")}</div>
      <div class="rb-info-row"><span class="rb-info-k">源码位置：</span><button id="btn-info-jump" class="rb-btn-link">${esc(ep.relPath)}:${ep.line + 1}</button></div>
    `;
    const btn = document.getElementById("btn-info-jump");
    if (btn) btn.addEventListener("click", () => openSource(ep));
  }

  function renderKvList(containerId, items, kind) {
    const box = el(containerId);
    box.innerHTML = "";
    items.forEach((item, idx) => {
      const row = document.createElement("div");
      row.className = "rb-kv-row";
      row.innerHTML = `
        <input type="checkbox" ${item.enabled !== false ? "checked" : ""} />
        <input type="text" placeholder="key" value="${escAttr(item.key || "")}" />
        <input type="text" placeholder="value" value="${escAttr(item.value || "")}" />
        <button class="rb-icon-btn" title="删除">×</button>
      `;
      const [chk, kIn, vIn, del] = row.children;
      chk.addEventListener("change", () => {
        item.enabled = chk.checked;
        if (kind === "params") syncUrlFromParams();
        updateBadges();
      });
      kIn.addEventListener("input", () => {
        item.key = kIn.value;
        if (kind === "params") syncUrlFromParams();
      });
      vIn.addEventListener("input", () => {
        item.value = vIn.value;
        if (kind === "params") syncUrlFromParams();
      });
      del.addEventListener("click", () => {
        items.splice(idx, 1);
        renderKvList(containerId, items, kind);
        if (kind === "params") syncUrlFromParams();
      });
      box.appendChild(row);
    });
    updateBadges();
  }

  function updateBadges() {
    el("badge-headers").textContent = String(state.headers.filter((h) => h.enabled !== false && h.key.trim()).length);
    el("badge-params").textContent = String(state.params.filter((p) => p.enabled !== false && p.key.trim()).length);
  }

  function buildUrlWithParams(baseUrl, params) {
    const baseOnly = (baseUrl || "").split("?")[0];
    const qs = (params || [])
      .filter((p) => p.enabled !== false && p.key && p.key.trim())
      .map((p) => `${encodeURIComponent(p.key.trim())}=${encodeURIComponent(p.value || "")}`)
      .join("&");
    return qs ? `${baseOnly}?${qs}` : baseOnly;
  }

  function syncUrlFromParams() {
    el("req-url").value = buildUrlWithParams(el("req-url").value, state.params);
  }

  function renderEnvs() {
    const sel = el("env-select");
    sel.innerHTML = "";
    for (const env of state.environments) {
      const opt = document.createElement("option");
      opt.value = env.id;
      opt.textContent = env.baseUrl ? `${env.name} (${env.baseUrl})` : env.name;
      sel.appendChild(opt);
    }
    sel.value = state.activeEnvId;
  }

  function sendCurrentRequest() {
    const method = el("req-method").value;
    const url = el("req-url").value.trim();
    const hdrs = state.headers
      .filter((h) => h.enabled !== false && h.key.trim())
      .map((h) => [h.key.trim(), h.value || ""]);
    const body = el("body-type").value === "none" ? null : el("req-body").value;

    state.seq += 1;
    const seq = state.seq;
    el("btn-send").disabled = true;
    el("btn-send").textContent = "Sending...";
    switchTab("response");
    el("resp-settings-banner").classList.add("hidden");
    el("resp-output").textContent = "正在请求...";

    state.history.unshift({
      method,
      url,
      headers: JSON.parse(JSON.stringify(state.headers)),
      params: JSON.parse(JSON.stringify(state.params)),
      bodyType: el("body-type").value,
      bodyText: el("req-body").value,
      ts: new Date().toLocaleTimeString(),
    });
    state.history = state.history.slice(0, 40);
    renderHistory();
    persistState();

    post({ op: "sendRequest", seq, method, url, headers: hdrs, body });
  }

  function renderResponse(resp) {
    el("btn-send").disabled = false;
    el("btn-send").textContent = "Send";
    state.lastResponse = resp;

    const pill = el("resp-status-pill");
    const badge = el("badge-status");
    if (resp.status > 0) {
      pill.textContent = `${resp.status}`;
      pill.className = "rb-status-pill " + (resp.status < 400 ? "st-ok" : "st-err");
      pill.classList.remove("hidden");
      badge.textContent = String(resp.status);
      badge.classList.remove("hidden");
    } else {
      pill.textContent = "ERR";
      pill.className = "rb-status-pill st-err";
      pill.classList.remove("hidden");
      badge.textContent = "ERR";
      badge.classList.remove("hidden");
    }

    el("resp-time").textContent = `${resp.elapsedMs || 0} ms`;
    el("resp-size").textContent = `${resp.sizeBytes || 0} B`;

    if (resp.needsSettingsHint) {
      el("resp-banner-text").textContent = resp.error || "需要授权网络域名";
      el("resp-settings-banner").classList.remove("hidden");
    } else {
      el("resp-settings-banner").classList.add("hidden");
    }

    renderResponseContent();
  }

  function renderResponseContent() {
    const resp = state.lastResponse;
    if (!resp) return;
    if (resp.error) {
      el("resp-output").textContent = resp.error;
      return;
    }
    if (state.respViewMode === "headers") {
      el("resp-output").textContent = (resp.headers || []).map(([k, v]) => `${k}: ${v}`).join("\n") || "(无响应头)";
      return;
    }
    try {
      const parsed = JSON.parse(resp.body);
      el("resp-output").textContent = JSON.stringify(parsed, null, 2);
    } catch (_) {
      el("resp-output").textContent = resp.body || "(空响应体)";
    }
  }

  function renderHistory() {
    const box = el("history-list");
    box.innerHTML = "";
    if (state.history.length === 0) {
      box.innerHTML = `<div class="rb-muted">暂无历史请求</div>`;
      return;
    }
    state.history.forEach((h) => {
      const row = document.createElement("div");
      row.className = "rb-history-row";
      row.innerHTML = `
        <span class="rb-method-tag ${methodClass(h.method)}">${esc(h.method)}</span>
        <span class="rb-ep-path">${esc(h.url)}</span>
        <span class="rb-count-pill">${esc(h.ts || "")}</span>
      `;
      row.addEventListener("click", () => {
        el("req-method").value = h.method;
        el("req-url").value = h.url;
        state.headers = JSON.parse(JSON.stringify(h.headers || []));
        state.params = JSON.parse(JSON.stringify(h.params || []));
        el("body-type").value = h.bodyType || "json";
        el("req-body").value = h.bodyText || "";
        renderKvList("headers-list", state.headers, "headers");
        renderKvList("params-list", state.params, "params");
      });
      box.appendChild(row);
    });
  }

  function switchTab(name) {
    document.querySelectorAll(".rb-tab").forEach((b) => b.classList.toggle("active", b.dataset.tab === name));
    document.querySelectorAll(".rb-panel").forEach((p) => p.classList.toggle("active", p.id === `panel-${name}`));
  }

  function openEnvModal() {
    renderEnvEditorRows();
    el("env-modal").classList.remove("hidden");
  }

  function renderEnvEditorRows() {
    const box = el("env-editor-list");
    box.innerHTML = "";
    state.environments.forEach((env, idx) => {
      const row = document.createElement("div");
      row.className = "rb-env-item";
      const isAuto = env.id === "auto";
      row.innerHTML = `
        <input type="text" value="${escAttr(env.name)}" placeholder="环境名" ${isAuto ? "disabled" : ""} />
        <input type="text" value="${escAttr(env.baseUrl)}" placeholder="${isAuto ? "留空则自动读取 application.yml" : "http://localhost:8080"}" ${isAuto ? "disabled" : ""} />
        <button class="rb-icon-btn" ${isAuto ? "disabled" : ""} title="删除">×</button>
      `;
      const [nIn, uIn, del] = row.children;
      nIn.addEventListener("input", () => (env.name = nIn.value));
      uIn.addEventListener("input", () => (env.baseUrl = uIn.value));
      del.addEventListener("click", () => {
        if (!isAuto) {
          state.environments.splice(idx, 1);
          if (state.activeEnvId === env.id) state.activeEnvId = "auto";
          renderEnvEditorRows();
        }
      });
      box.appendChild(row);
    });
  }

  // Draggable splitter
  const splitter = el("splitter");
  const treePane = el("tree-pane");
  const splitContainer = el("split-container");
  let dragging = false;
  splitter.addEventListener("mousedown", () => (dragging = true));
  window.addEventListener("mousemove", (e) => {
    if (!dragging) return;
    const rect = splitContainer.getBoundingClientRect();
    const pct = ((e.clientY - rect.top) / rect.height) * 100;
    treePane.style.height = `${Math.max(18, Math.min(78, pct))}%`;
  });
  window.addEventListener("mouseup", () => (dragging = false));

  // Event wiring
  document.querySelectorAll(".rb-tab").forEach((b) =>
    b.addEventListener("click", () => switchTab(b.dataset.tab))
  );

  el("btn-refresh").addEventListener("click", () => post({ op: "refresh" }));
  el("btn-settings").addEventListener("click", () => post({ op: "openSettings" }));
  el("btn-open-settings-grant").addEventListener("click", () => post({ op: "openSettings" }));

  el("search-input").addEventListener("input", (e) => {
    state.searchText = e.target.value;
    el("btn-clear-search").classList.toggle("hidden", !state.searchText);
    renderTree();
  });
  el("btn-clear-search").addEventListener("click", () => {
    state.searchText = "";
    el("search-input").value = "";
    el("btn-clear-search").classList.add("hidden");
    renderTree();
  });
  el("method-filter").addEventListener("change", (e) => {
    state.methodFilter = e.target.value;
    renderTree();
  });
  const GROUP_MODES = ["module_ctrl", "ctrl", "module"];
  const GROUP_MODE_TITLES = {
    module_ctrl: "当前分组：模块 › 控制器注释（点击切换）",
    ctrl: "当前分组：按控制器注释（点击切换）",
    module: "当前分组：仅按模块（点击切换）",
  };
  el("btn-group-mode").addEventListener("click", () => {
    const idx = GROUP_MODES.indexOf(state.groupMode);
    state.groupMode = GROUP_MODES[(idx + 1) % GROUP_MODES.length];
    el("btn-group-mode").title = GROUP_MODE_TITLES[state.groupMode];
    persistState();
    renderTree();
  });
  el("btn-expand-all").addEventListener("click", () => {
    state.endpoints.forEach((e) => {
      state.expandedModules.add(e.module);
      state.expandedControllers.add(`${e.module}::${e.controller}::${e.relPath}`);
    });
    renderTree();
  });
  el("btn-collapse-all").addEventListener("click", () => {
    state.expandedModules.clear();
    state.expandedControllers.clear();
    renderTree();
  });

  el("btn-new-req").addEventListener("click", () => {
    state.selectedEndpointId = null;
    el("req-method").value = "GET";
    el("req-url").value = currentBaseUrl(null) + "/";
    state.headers = [{ key: "Content-Type", value: "application/json", enabled: true }];
    state.params = [];
    el("body-type").value = "none";
    el("req-body").value = "";
    el("selected-ep-hint").textContent = "新建请求";
    renderKvList("headers-list", state.headers, "headers");
    renderKvList("params-list", state.params, "params");
    renderTree();
  });

  el("env-select").addEventListener("change", (e) => {
    state.activeEnvId = e.target.value;
    persistState();
    const ep = state.endpoints.find((x) => x.id === state.selectedEndpointId);
    if (ep) selectEndpoint(ep);
  });

  el("btn-manage-env").addEventListener("click", openEnvModal);
  el("btn-close-env-modal").addEventListener("click", () => el("env-modal").classList.add("hidden"));
  el("btn-add-env-row").addEventListener("click", () => {
    state.environments.push({
      id: `env_${Date.now()}`,
      name: "测试环境",
      baseUrl: "https://api.example.com",
    });
    renderEnvEditorRows();
  });
  el("btn-save-envs").addEventListener("click", () => {
    el("env-modal").classList.add("hidden");
    renderEnvs();
    persistState();
    const ep = state.endpoints.find((x) => x.id === state.selectedEndpointId);
    if (ep) selectEndpoint(ep);
  });

  el("btn-send").addEventListener("click", sendCurrentRequest);
  el("req-url").addEventListener("keydown", (e) => {
    if (e.key === "Enter") sendCurrentRequest();
  });

  el("btn-add-header").addEventListener("click", () => {
    state.headers.push({ key: "", value: "", enabled: true });
    renderKvList("headers-list", state.headers, "headers");
  });
  el("btn-add-param").addEventListener("click", () => {
    state.params.push({ key: "", value: "", enabled: true });
    renderKvList("params-list", state.params, "params");
  });
  el("btn-pretty-body").addEventListener("click", () => {
    try {
      const obj = JSON.parse(el("req-body").value);
      el("req-body").value = JSON.stringify(obj, null, 2);
    } catch (_) {}
  });
  el("btn-resp-mode").addEventListener("click", () => {
    state.respViewMode = state.respViewMode === "body" ? "headers" : "body";
    el("btn-resp-mode").textContent = state.respViewMode === "body" ? "Headers" : "Body";
    renderResponseContent();
  });
  el("btn-copy-resp").addEventListener("click", () => {
    if (navigator.clipboard && el("resp-output").textContent) {
      navigator.clipboard.writeText(el("resp-output").textContent).catch(() => {});
    }
  });
  el("btn-clear-history").addEventListener("click", () => {
    state.history = [];
    renderHistory();
    persistState();
  });

  window.openidea.onMessage((raw) => {
    let msg;
    try {
      msg = JSON.parse(raw);
    } catch (_) {
      return;
    }
    if (msg.op === "init") {
      state.projectRoot = msg.projectRoot || "";
      state.projectName = msg.projectName || "project";
      state.defaultBaseUrl = msg.defaultBaseUrl || "http://localhost:8080";
      state.endpoints = (msg.scan && msg.scan.endpoints) || [];
      el("project-badge").textContent = state.projectName;
      el("scan-elapsed").textContent = msg.scan ? `${msg.scan.elapsedMs}ms` : "";

      if (msg.savedState) {
        if (Array.isArray(msg.savedState.environments) && msg.savedState.environments.length > 0) {
          state.environments = msg.savedState.environments;
        }
        if (msg.savedState.activeEnvId) state.activeEnvId = msg.savedState.activeEnvId;
        if (msg.savedState.schemaVersion >= 3 && GROUP_MODES.includes(msg.savedState.groupMode)) {
          state.groupMode = msg.savedState.groupMode;
        } else {
          state.groupMode = "module_ctrl";
        }
        el("btn-group-mode").title = GROUP_MODE_TITLES[state.groupMode];
        if (Array.isArray(msg.savedState.history)) {
          state.history = msg.savedState.history;
        }
      }
      if (msg.scan && msg.scan.modules && msg.scan.modules.length <= 2) {
        msg.scan.modules.forEach((m) => state.expandedModules.add(m));
      }
      renderEnvs();
      renderHistory();
      renderKvList("headers-list", state.headers, "headers");
      renderKvList("params-list", state.params, "params");
      renderTree();
      if (msg.pendingSelectId) {
        const ep = state.endpoints.find((x) => x.id === msg.pendingSelectId);
        if (ep) selectEndpoint(ep, true);
      }
    } else if (msg.op === "httpResponse") {
      renderResponse(msg);
    } else if (msg.op === "selectEndpoint") {
      const ep = state.endpoints.find((x) => x.id === msg.endpointId);
      if (ep) selectEndpoint(ep, true);
    }
  });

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

  post({ op: "ready" });
})();
