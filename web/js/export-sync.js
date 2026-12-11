(() => {
  const RB = window.__RB;
  const { state, el, post, persistState, showToast, countEnabledKeyed, copyTextToClipboard } = RB;

  function hideContextMenu() {
    const menu = el("tree-context-menu");
    if (menu) menu.classList.add("hidden");
  }

  function openTreeContextMenu(e, label, endpoints) {
    e.preventDefault();
    e.stopPropagation();
    const list = Array.isArray(endpoints) ? endpoints : [];
    state.contextTarget = { label, endpoints: list };
    const menu = el("tree-context-menu");
    el("ctx-target-label").textContent = `${label} (${list.length})`;
    menu.classList.remove("hidden");
    const rect = menu.getBoundingClientRect();
    const left = Math.min(e.clientX, Math.max(8, window.innerWidth - rect.width - 8));
    const top = Math.min(e.clientY, Math.max(8, window.innerHeight - rect.height - 8));
    menu.style.left = `${left}px`;
    menu.style.top = `${top}px`;
  }

  function applyScopeSelection(prefix, verb) {
    const totalCount = state.endpoints.length;
    const selList = (state.contextTarget && state.contextTarget.endpoints) || [];
    el(`${prefix}-scope-all-label`).textContent = `${verb}全部(${totalCount})`;
    el(`${prefix}-scope-sel-label`).textContent = `${verb}选中接口(${selList.length})`;
    const selRadio = document.querySelector(`input[name="${prefix}-scope"][value="selected"]`);
    const allRadio = document.querySelector(`input[name="${prefix}-scope"][value="all"]`);
    if (selList.length > 0) {
      selRadio.checked = true;
      selRadio.disabled = false;
    } else {
      allRadio.checked = true;
      selRadio.disabled = true;
    }
  }

  function selectedTargetEndpointIds(scopeRadioName) {
    const checked = document.querySelector(`input[name="${scopeRadioName}"]:checked`);
    if (checked && checked.value === "selected" && state.contextTarget && state.contextTarget.endpoints.length > 0) {
      return state.contextTarget.endpoints.map((ep) => ep.id);
    }
    return null;
  }

  function activeEnvBaseUrlOverride() {
    const env = RB.activeEnvironment();
    if (env && env.baseUrl && env.baseUrl.trim()) return env.baseUrl.trim();
    return null;
  }

  function openExportModal() {
    applyScopeSelection("exp", "导出");
    el("exp-project-name").value = state.projectName || "project";
    el("exp-envs-hint").textContent = `包含环境配置 (${state.environments.length} 个)`;
    el("exp-headers-hint").textContent = `包含全局请求头 (${countEnabledKeyed(state.globalHeaders)} 个)`;
    el("exp-status").classList.add("hidden");
    el("btn-confirm-export").disabled = false;
    el("btn-copy-export").disabled = false;
    el("export-modal").classList.remove("hidden");
  }

  function triggerExport(copyOnly) {
    const target = (document.querySelector('input[name="exp-target"]:checked') || {}).value || "markdown";
    const bodyFormat = (document.querySelector('input[name="exp-body-format"]:checked') || {}).value || "json";
    const appendBaseUrl = el("exp-append-base").checked;
    const statusBox = el("exp-status");
    statusBox.className = "rb-dialog-status info";
    statusBox.textContent = "正在生成导出内容...";
    statusBox.classList.remove("hidden");
    el("btn-confirm-export").disabled = true;
    el("btn-copy-export").disabled = true;

    post({
      op: "exportApis",
      copyOnly,
      options: {
        target,
        projectName: el("exp-project-name").value.trim() || state.projectName || "project",
        filterNonHttp: el("exp-filter-http").checked,
        appendBaseUrl,
        prefixOnly: appendBaseUrl && el("exp-prefix-only").checked,
        baseUrlOverride: activeEnvBaseUrlOverride(),
        bodyFormat,
        includeEnvs: el("exp-include-envs").checked,
        includeGlobalHeaders: el("exp-include-headers").checked,
        environments: state.environments,
        globalHeaders: state.globalHeaders,
        endpointIds: selectedTargetEndpointIds("exp-scope"),
      },
    });
  }

  function updateSyncPlatformFields(platform) {
    const isApifox = platform === "apifox";
    const isYapi = platform === "yapi";
    el("lbl-sync-project-id").classList.toggle("hidden", !isApifox);
    el("sync-project-id").classList.toggle("hidden", !isApifox);
    el("lbl-sync-overwrite").classList.toggle("hidden", !isApifox);
    el("sync-ep-overwrite").classList.toggle("hidden", !isApifox);
    el("lbl-sync-folder").classList.toggle("hidden", !isApifox);
    el("sync-folder-name").classList.toggle("hidden", !isApifox);
    el("lbl-sync-yapi-merge").classList.toggle("hidden", !isYapi);
    el("sync-yapi-merge").classList.toggle("hidden", !isYapi);

    const urlIn = el("sync-server-url");
    if (isApifox && (!urlIn.value || urlIn.value.includes("/api/open/"))) {
      urlIn.value = state.syncConfig.serverUrl || "https://api.apifox.com";
      urlIn.placeholder = "https://api.apifox.com";
    } else if (isYapi && (urlIn.value === "https://api.apifox.com" || !urlIn.value)) {
      urlIn.value = "";
      urlIn.placeholder = "http://yapi.example.com";
    } else if (!isApifox && !isYapi) {
      urlIn.placeholder = "https://example.com/openapi/import";
    }
  }

  function openSyncModal() {
    applyScopeSelection("sync", "同步");
    const cfg = state.syncConfig || {};
    const platform = cfg.platform || "apifox";
    const pRadio = document.querySelector(`input[name="sync-platform"][value="${platform}"]`);
    if (pRadio) pRadio.checked = true;
    el("sync-server-url").value = cfg.serverUrl || (platform === "apifox" ? "https://api.apifox.com" : "");
    el("sync-project-id").value = cfg.projectId || "";
    el("sync-token").value = cfg.token || "";
    el("sync-ep-overwrite").value = cfg.endpointOverwriteBehavior || "AUTO_MERGE";
    el("sync-folder-name").value = cfg.folderName || "";
    el("sync-yapi-merge").value = cfg.yapiMerge || "mergin";
    updateSyncPlatformFields(platform);

    el("sync-result-box").classList.add("hidden");
    el("sync-settings-row").classList.add("hidden");
    el("btn-confirm-sync").disabled = false;
    el("btn-confirm-sync").textContent = "开始同步";
    el("sync-modal").classList.remove("hidden");
  }

  function handleExportSyncMessage(msg) {
    if (msg.op === "exportResult") {
      el("btn-confirm-export").disabled = false;
      el("btn-copy-export").disabled = false;
      const statusBox = el("exp-status");
      if (!msg.ok) {
        statusBox.className = "rb-dialog-status err";
        statusBox.textContent = msg.error || "导出失败";
        statusBox.classList.remove("hidden");
        return true;
      }
      if (msg.copyOnly) {
        copyTextToClipboard(
          msg.content || "",
          () => {
            statusBox.className = "rb-dialog-status ok";
            statusBox.textContent = `已复制 ${msg.exportedCount} 个接口的导出内容到剪贴板`;
            statusBox.classList.remove("hidden");
            showToast(`已复制 ${msg.exportedCount} 个接口导出内容`);
          },
          () => {
            statusBox.className = "rb-dialog-status err";
            statusBox.textContent = "写入剪贴板失败，请检查权限或使用保存文件。";
            statusBox.classList.remove("hidden");
          }
        );
      } else {
        Promise.resolve(
          window.openidea.saveFile({
            name: msg.filename || "restfulbox-export.txt",
            data: msg.content || "",
          })
        )
          .then((savedPath) => {
            if (savedPath) {
              el("export-modal").classList.add("hidden");
              showToast(`已导出 ${msg.exportedCount} 个接口 -> ${msg.filename}`);
            } else {
              statusBox.className = "rb-dialog-status info";
              statusBox.textContent = "已取消保存文件。";
              statusBox.classList.remove("hidden");
            }
          })
          .catch((err) => {
            statusBox.className = "rb-dialog-status err";
            statusBox.textContent = `保存文件失败: ${err}`;
            statusBox.classList.remove("hidden");
          });
      }
      return true;
    }
    if (msg.op === "syncResult") {
      el("btn-confirm-sync").disabled = false;
      el("btn-confirm-sync").textContent = "开始同步";
      const box = el("sync-result-box");
      box.className = "rb-dialog-status " + (msg.ok ? "ok" : "err");
      box.textContent = msg.message || (msg.ok ? "同步成功" : "同步失败");
      box.classList.remove("hidden");
      el("sync-settings-row").classList.toggle("hidden", !msg.needsSettingsHint);
      if (msg.ok) showToast(msg.message || "同步完成");
      return true;
    }
    return false;
  }

  document.addEventListener("click", (e) => {
    const menu = el("tree-context-menu");
    if (menu && !menu.contains(e.target)) hideContextMenu();
  });
  el("tree-scroll").addEventListener("scroll", hideContextMenu);
  el("ctx-export-btn").addEventListener("click", () => {
    hideContextMenu();
    openExportModal();
  });
  el("ctx-sync-btn").addEventListener("click", () => {
    hideContextMenu();
    openSyncModal();
  });

  el("btn-close-export-modal").addEventListener("click", () => el("export-modal").classList.add("hidden"));
  el("btn-cancel-export").addEventListener("click", () => el("export-modal").classList.add("hidden"));
  el("exp-append-base").addEventListener("change", (e) => {
    const sub = el("exp-prefix-only");
    sub.disabled = !e.target.checked;
    if (!e.target.checked) sub.checked = false;
  });
  el("btn-confirm-export").addEventListener("click", () => triggerExport(false));
  el("btn-copy-export").addEventListener("click", () => triggerExport(true));

  document.querySelectorAll('input[name="sync-platform"]').forEach((r) =>
    r.addEventListener("change", (e) => updateSyncPlatformFields(e.target.value))
  );
  el("btn-close-sync-modal").addEventListener("click", () => el("sync-modal").classList.add("hidden"));
  el("btn-cancel-sync").addEventListener("click", () => el("sync-modal").classList.add("hidden"));
  el("btn-sync-open-settings").addEventListener("click", () => post({ op: "openSettings" }));

  el("btn-confirm-sync").addEventListener("click", () => {
    const platform = (document.querySelector('input[name="sync-platform"]:checked') || {}).value || "apifox";
    state.syncConfig = {
      platform,
      serverUrl: el("sync-server-url").value.trim(),
      projectId: el("sync-project-id").value.trim(),
      token: el("sync-token").value.trim(),
      endpointOverwriteBehavior: el("sync-ep-overwrite").value,
      folderName: el("sync-folder-name").value.trim(),
      yapiMerge: el("sync-yapi-merge").value,
    };
    persistState();

    const box = el("sync-result-box");
    box.className = "rb-dialog-status info";
    box.textContent = "正在推送接口到目标平台...";
    box.classList.remove("hidden");
    el("sync-settings-row").classList.add("hidden");
    el("btn-confirm-sync").disabled = true;
    el("btn-confirm-sync").textContent = "同步中...";

    post({
      op: "syncApis",
      projectName: state.projectName || "RestfulBox",
      config: {
        ...state.syncConfig,
        schemaOverwriteBehavior: "OVERWRITE_EXISTING",
        filterNonHttp: el("sync-filter-http").checked,
        appendBaseUrl: el("sync-prefix-only").checked,
        prefixOnly: el("sync-prefix-only").checked,
        baseUrlOverride: activeEnvBaseUrlOverride(),
        bodyFormat: "document",
        includeEnvs: false,
        includeGlobalHeaders: (state.globalHeaders || []).length > 0,
        environments: state.environments,
        globalHeaders: state.globalHeaders,
        endpointIds: selectedTargetEndpointIds("sync-scope"),
      },
    });
  });

  Object.assign(RB, {
    hideContextMenu,
    openTreeContextMenu,
    handleExportSyncMessage,
  });
})();
