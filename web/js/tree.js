(() => {
  const RB = window.__RB;
  const { state, el, esc, persistState, openSource } = RB;

  const CHEVRON_SVG = `<svg viewBox="0 0 12 12" fill="none" aria-hidden="true"><path d="M4.25 2.5L7.75 6L4.25 9.5" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  const MODULE_ICON_SVG = `<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M1.75 4.25C1.75 3.42 2.42 2.75 3.25 2.75H6.15L7.45 4.25H13.25C14.08 4.25 14.75 4.92 14.75 5.75V8.5M1.75 4.25V12.25C1.75 13.08 2.42 13.75 3.25 13.75H9.25" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/><rect x="10.25" y="9.75" width="4.25" height="4.25" rx="0.9" fill="#3574f0" fill-opacity="0.18" stroke="#3574f0" stroke-width="1.15"/></svg>`;
  const FOLDER_ICON_SVG = `<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M1.75 4.25C1.75 3.42 2.42 2.75 3.25 2.75H6.15L7.45 4.25H13.25C14.08 4.25 14.75 4.92 14.75 5.75V12.25C14.75 13.08 14.08 13.75 13.25 13.75H3.25C2.42 13.75 1.75 13.08 1.75 12.25V4.25Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/></svg>`;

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
    return ["GET", "POST", "PUT", "DELETE", "PATCH"].includes(m) ? `m-${m}` : "m-OTHER";
  }

  function shortMethod(m) {
    if (m === "GET") return "G";
    if (m === "POST") return "P";
    if (m === "PUT") return "U";
    if (m === "DELETE") return "D";
    return m;
  }

  function nudgeTreePaint() {
    const listEl = el("tree-list");
    if (listEl) void listEl.offsetHeight;
  }

  function toggleTreeBranch(expandedSet, key, rowEl, childrenEl, fillChildren) {
    const nextOpen = !expandedSet.has(key);
    if (nextOpen) {
      expandedSet.add(key);
      if (childrenEl.childElementCount === 0) fillChildren();
      childrenEl.classList.remove("hidden");
    } else {
      expandedSet.delete(key);
      childrenEl.classList.add("hidden");
    }
    const caret = rowEl.querySelector(".rb-caret");
    if (caret) caret.classList.toggle("open", nextOpen);
    nudgeTreePaint();
  }

  function controllerGroupKey(ep) {
    const tag = (ep.controllerSummary || "").trim();
    return tag ? `${ep.module}::tag::${tag}` : `${ep.module}::cls::${ep.controller}::${ep.relPath}`;
  }

  function renderEndpointRow(ep, indentPx) {
    const row = document.createElement("div");
    row.className = "rb-tree-node" + (state.selectedEndpointId === ep.id ? " selected" : "");
    row.dataset.epId = ep.id;
    row.style.paddingLeft = `${indentPx}px`;
    row.title = ep.summary
      ? `${ep.httpMethod} ${ep.path}\n${ep.summary}\n${ep.relPath}:${ep.line + 1}`
      : `${ep.httpMethod} ${ep.path}\n${ep.relPath}:${ep.line + 1}`;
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
      RB.selectEndpoint(ep);
    });
    row.addEventListener("dblclick", () => openSource(ep));
    row.addEventListener("contextmenu", (e) => {
      const label = ep.summary ? `${ep.summary} (${ep.httpMethod})` : `${ep.httpMethod} ${ep.path}`;
      RB.openTreeContextMenu(e, label, [ep]);
    });
    return row;
  }

  function renderControllerGroups(container, eps, searching, modPrefix) {
    const byCtrl = new Map();
    for (const ep of eps) {
      const key = controllerGroupKey(ep);
      if (!byCtrl.has(key)) byCtrl.set(key, []);
      byCtrl.get(key).push(ep);
    }
    const sortedCtrls = Array.from(byCtrl.entries()).sort((a, b) => {
      const la = a[1][0].controllerSummary || a[1][0].controller;
      const lb = b[1][0].controllerSummary || b[1][0].controller;
      return la.localeCompare(lb, "zh-CN");
    });
    const baseIndent = modPrefix ? 20 : 8;
    const epIndent = modPrefix ? 36 : 24;
    for (const [ctrlKey, ctrlEps] of sortedCtrls) {
      const ctrlOpen = searching || state.expandedControllers.has(ctrlKey);
      const ctrlRow = document.createElement("div");
      ctrlRow.className = "rb-tree-node";
      ctrlRow.style.paddingLeft = `${baseIndent}px`;
      const first = ctrlEps[0];
      const ctrlTitle = first.controllerSummary || first.controller;
      ctrlRow.title = first.controllerSummary
        ? `${first.controllerSummary} (${first.controller} · ${first.module})`
        : `${first.controller} (${first.module})`;
      ctrlRow.innerHTML = `<span class="rb-caret${ctrlOpen ? " open" : ""}">${CHEVRON_SVG}</span><span class="rb-folder-icon">${FOLDER_ICON_SVG}</span><span class="rb-ctrl-label">${esc(ctrlTitle)}</span><span class="rb-count-pill">${ctrlEps.length}</span>`;

      const ctrlChildren = document.createElement("div");
      ctrlChildren.className = "rb-tree-children" + (ctrlOpen ? "" : " hidden");
      if (ctrlOpen) {
        for (const ep of ctrlEps) ctrlChildren.appendChild(renderEndpointRow(ep, epIndent));
      }

      ctrlRow.addEventListener("click", () => {
        toggleTreeBranch(state.expandedControllers, ctrlKey, ctrlRow, ctrlChildren, () => {
          for (const ep of ctrlEps) ctrlChildren.appendChild(renderEndpointRow(ep, epIndent));
        });
      });
      ctrlRow.addEventListener("contextmenu", (e) => {
        RB.openTreeContextMenu(e, ctrlTitle, ctrlEps);
      });
      container.appendChild(ctrlRow);
      container.appendChild(ctrlChildren);
    }
  }

  function renderTree() {
    const list = filteredEndpoints();
    const total = state.endpoints.length;
    el("tree-count-label").textContent =
      list.length === total ? `共 ${total} 个接口` : `筛选 ${list.length} / ${total} 个接口`;

    const scroller = el("tree-scroll");
    const container = el("tree-list") || scroller;
    const prevScrollTop = scroller ? scroller.scrollTop : 0;

    if (list.length === 0) {
      const empty = document.createElement("div");
      empty.className = "rb-muted";
      empty.style.padding = "12px";
      empty.textContent = total === 0 ? "未扫描到 Spring MVC / Feign / JAX-RS 接口" : "无匹配接口";
      container.replaceChildren(empty);
      nudgeTreePaint();
      return;
    }

    const byModule = new Map();
    for (const ep of list) {
      if (!byModule.has(ep.module)) byModule.set(ep.module, []);
      byModule.get(ep.module).push(ep);
    }

    const searching = state.searchText.trim().length > 0 || state.methodFilter !== "ALL";
    const singleModule = byModule.size <= 1;
    const frag = document.createDocumentFragment();

    if (state.groupMode === "ctrl" || (state.groupMode === "module_ctrl" && singleModule)) {
      renderControllerGroups(frag, list, searching, "");
      container.replaceChildren(frag);
      if (scroller) scroller.scrollTop = prevScrollTop;
      nudgeTreePaint();
      return;
    }

    for (const [modName, modEps] of byModule.entries()) {
      const modOpen = searching || state.expandedModules.has(modName);
      const modRow = document.createElement("div");
      modRow.className = "rb-tree-node";
      modRow.innerHTML = `<span class="rb-caret${modOpen ? " open" : ""}">${CHEVRON_SVG}</span><span class="rb-module-icon">${MODULE_ICON_SVG}</span><span class="rb-mod-label">${esc(modName)}</span><span class="rb-count-pill">${modEps.length}</span>`;

      const modChildren = document.createElement("div");
      modChildren.className = "rb-tree-children" + (modOpen ? "" : " hidden");
      if (modOpen) {
        renderControllerGroups(modChildren, modEps, searching, modName);
      }

      modRow.addEventListener("click", () => {
        toggleTreeBranch(state.expandedModules, modName, modRow, modChildren, () =>
          renderControllerGroups(modChildren, modEps, searching, modName)
        );
      });
      modRow.addEventListener("contextmenu", (e) => {
        RB.openTreeContextMenu(e, `模块: ${modName}`, modEps);
      });
      frag.appendChild(modRow);
      frag.appendChild(modChildren);
    }

    container.replaceChildren(frag);
    if (scroller) scroller.scrollTop = prevScrollTop;
    nudgeTreePaint();
  }

  function updateTreeSelection(epId) {
    const listEl = el("tree-list") || el("tree-scroll");
    if (!listEl) return;
    listEl.querySelectorAll(".rb-tree-node.selected").forEach((node) => node.classList.remove("selected"));
    const targetRow = Array.from(listEl.querySelectorAll(".rb-tree-node[data-ep-id]")).find(
      (n) => n.dataset && n.dataset.epId === epId
    );
    if (targetRow) {
      targetRow.classList.add("selected");
    } else {
      renderTree();
    }
    nudgeTreePaint();
  }

  function scrollToEndpointRow(epId, attempt = 0) {
    requestAnimationFrame(() => {
      const container = el("tree-scroll");
      const listEl = el("tree-list") || container;
      const targetRow = Array.from(listEl.querySelectorAll(".rb-tree-node[data-ep-id]")).find(
        (n) => n.dataset && n.dataset.epId === epId
      );
      if (!targetRow) return;
      if (container.clientHeight <= 0 && attempt < 15) {
        setTimeout(() => scrollToEndpointRow(epId, attempt + 1), 40);
        return;
      }
      const centerRow = () => {
        const cRect = container.getBoundingClientRect();
        const rRect = targetRow.getBoundingClientRect();
        if (cRect.height <= 0) return;
        const delta = rRect.top - cRect.top - (cRect.height - rRect.height) / 2;
        container.scrollTop = Math.max(0, container.scrollTop + delta);
      };
      centerRow();
      targetRow.classList.remove("rb-flash");
      void targetRow.offsetWidth;
      targetRow.classList.add("rb-flash");
      if (attempt === 0) {
        setTimeout(() => {
          if (state.selectedEndpointId === epId) centerRow();
        }, 100);
        setTimeout(() => {
          if (state.selectedEndpointId === epId) centerRow();
        }, 240);
      }
    });
  }

  const GROUP_MODES = ["module_ctrl", "ctrl"];
  const GROUP_MODE_TITLES = {
    module_ctrl: "当前分组：模块 › 控制器注释/Tag（点击切换）",
    ctrl: "当前分组：按控制器注释/Tag（点击切换）",
  };
  const GROUP_MODE_MODULE_CTRL_SVG = `<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><rect x="2.25" y="2.75" width="11.5" height="10.5" rx="1.5" stroke="currentColor" stroke-width="1.3"/><path d="M5.75 2.75V13.25M5.75 6.5H13.75M5.75 9.75H13.75" stroke="currentColor" stroke-width="1.25"/></svg>`;
  const GROUP_MODE_CTRL_SVG = `<svg viewBox="0 0 16 16" fill="none" aria-hidden="true"><path d="M2.5 4.25H13.5M2.5 8H13.5M2.5 11.75H10.5" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/></svg>`;

  function syncGroupModeButton() {
    const btn = el("btn-group-mode");
    btn.title = GROUP_MODE_TITLES[state.groupMode] || GROUP_MODE_TITLES.module_ctrl;
    btn.classList.toggle("active", state.groupMode === "ctrl");
    btn.innerHTML = state.groupMode === "ctrl" ? GROUP_MODE_CTRL_SVG : GROUP_MODE_MODULE_CTRL_SVG;
  }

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
  el("btn-group-mode").addEventListener("click", () => {
    const idx = GROUP_MODES.indexOf(state.groupMode);
    state.groupMode = GROUP_MODES[(idx + 1) % GROUP_MODES.length];
    syncGroupModeButton();
    persistState();
    renderTree();
  });
  el("btn-expand-all").addEventListener("click", () => {
    state.endpoints.forEach((e) => {
      state.expandedModules.add(e.module);
      state.expandedControllers.add(controllerGroupKey(e));
    });
    renderTree();
  });
  el("btn-collapse-all").addEventListener("click", () => {
    state.expandedModules.clear();
    state.expandedControllers.clear();
    renderTree();
  });

  Object.assign(RB, {
    GROUP_MODES,
    filteredEndpoints,
    methodClass,
    shortMethod,
    controllerGroupKey,
    renderTree,
    updateTreeSelection,
    scrollToEndpointRow,
    syncGroupModeButton,
  });
})();
