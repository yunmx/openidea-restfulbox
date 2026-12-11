mod export;
mod http_client;
mod model;
mod scanner;
mod search;
mod sync;

use export::{ExportOptions, export_endpoints};
use http_client::ProxyRequest;
use model::{ApiEndpoint, ProjectScanResult};
use sync::{SyncRequest, execute_sync};
use openidea_plugin::language_features::{Document as ProviderDoc, GutterAction, LanguageFeatures};
use openidea_plugin::search::{SearchPage, SearchProvider};
use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Error, Event, EventKind, Invocation, NotificationLevel, Plugin, Project,
    SubscriptionOptions, host, register_plugin,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const VIEW_ID: &str = "restfulbox";
const SEARCH_CATEGORY_APIS: &str = "apis";
const MAX_SCAN_FILES: u32 = 20000;

#[derive(Default)]
pub struct RestfulBox {
    scans: HashMap<String, ProjectScanResult>,
    last_generations: HashMap<String, u64>,
    pending_select_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InitPayload {
    op: &'static str,
    project_root: String,
    project_name: String,
    default_base_url: String,
    custom_host: String,
    scan: ProjectScanResult,
    saved_state: Option<Value>,
    pending_select_id: Option<String>,
}

impl RestfulBox {
    fn active_project(&self, ctx: &Invocation) -> Option<Project> {
        ctx.project()
            .or_else(host::invoking_project)
            .or_else(|| host::projects().ok().and_then(|mut v| v.pop()))
    }

    fn default_base_url() -> String {
        host::setting_string("baseUrl")
            .map(|s| s.trim().trim_end_matches('/').to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "http://localhost:8080".into())
    }

    fn custom_host() -> String {
        host::setting_string("customHost")
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    }

    fn exclude_tests() -> bool {
        host::setting_bool("excludeTests").unwrap_or(true)
    }

    fn request_timeout_ms() -> u32 {
        host::setting_number("requestTimeoutMs")
            .map(|n| n.clamp(1000.0, 120_000.0) as u32)
            .unwrap_or(30_000)
    }

    fn get_or_scan(&mut self, project: &Project, force: bool) -> Result<ProjectScanResult, Error> {
        let root = project.root()?;
        let generation = project.generation().unwrap_or(0);
        if !force
            && let Some(cached) = self.scans.get(&root)
            && self.last_generations.get(&root).copied() == Some(generation)
        {
            return Ok(cached.clone());
        }
        if !force
            && !self.scans.contains_key(&root)
            && let Some((cached_gen, cached)) = Self::load_scan_cache(&root)
            && cached_gen == generation
        {
            self.scans.insert(root.clone(), cached.clone());
            self.last_generations.insert(root, generation);
            return Ok(cached);
        }

        let start = std::time::Instant::now();
        let project_name = root
            .trim_end_matches(['/', '\\'])
            .rsplit(['/', '\\'])
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("project")
            .to_owned();

        let mut paths = Vec::new();
        for glob in [
            "**/pom.xml",
            "**/build.gradle",
            "**/build.gradle.kts",
            "settings.gradle",
            "settings.gradle.kts",
            "**/application*.yml",
            "**/application*.yaml",
            "**/application*.properties",
            "**/bootstrap*.yml",
            "**/bootstrap*.properties",
            "**/*.java",
            "**/*.kt",
        ] {
            if let Ok(found) = project.find_files(glob, MAX_SCAN_FILES) {
                paths.extend(found);
            }
        }
        paths.sort();
        paths.dedup();

        let mut files = Vec::with_capacity(paths.len());
        for p in paths {
            if let Ok(text) = project.read_file(&p) {
                files.push((p, text));
            }
        }

        let mut result = scanner::scan_files(
            &root,
            &project_name,
            &Self::default_base_url(),
            Self::exclude_tests(),
            &files,
        );
        result.elapsed_ms = start.elapsed().as_millis() as u64;

        Self::save_scan_cache(&root, generation, &result);
        self.scans.insert(root.clone(), result.clone());
        self.last_generations.insert(root, generation);
        Ok(result)
    }

    fn scan_cache_key(root: &str) -> String {
        format!("restfulbox:scan:v3:{root}")
    }

    fn load_scan_cache(root: &str) -> Option<(u64, ProjectScanResult)> {
        let raw = host::storage::get(&Self::scan_cache_key(root)).ok().flatten()?;
        serde_json::from_str(&raw).ok()
    }

    fn save_scan_cache(root: &str, generation: u64, scan: &ProjectScanResult) {
        if let Ok(raw) = serde_json::to_string(&(generation, scan)) {
            let _ = host::storage::set(&Self::scan_cache_key(root), &raw);
        }
    }

    fn storage_key(root: &str) -> String {
        format!("restfulbox:ui:{root}")
    }

    fn load_saved_state(root: &str) -> Option<Value> {
        let raw = host::storage::get(&Self::storage_key(root)).ok().flatten()?;
        serde_json::from_str(&raw).ok()
    }

    fn save_ui_state(root: &str, state: &Value) {
        if let Ok(raw) = serde_json::to_string(state) {
            let _ = host::storage::set(&Self::storage_key(root), &raw);
        }
    }

    fn post_init(&mut self, project: &Project, force: bool) -> Result<(), Error> {
        let scan = self.get_or_scan(project, force)?;
        let saved_state = Self::load_saved_state(&scan.project_root);
        let payload = InitPayload {
            op: "init",
            project_root: scan.project_root.clone(),
            project_name: scan.project_name.clone(),
            default_base_url: scan.default_base_url.clone(),
            custom_host: Self::custom_host(),
            scan,
            saved_state,
            pending_select_id: self.pending_select_id.clone(),
        };
        let json = serde_json::to_string(&payload).map_err(|e| Error::Failed(e.to_string()))?;
        let _ = host::post_view_message(VIEW_ID, &json);
        Ok(())
    }

    fn same_file(ep: &ApiEndpoint, path: &str) -> bool {
        let norm_ep = ep.file_path.replace('\\', "/");
        let norm_rel = ep.rel_path.replace('\\', "/");
        let norm_in = path.replace('\\', "/");
        norm_ep == norm_in
            || norm_rel == norm_in
            || norm_ep.ends_with(&format!("/{norm_in}"))
            || norm_in.ends_with(&format!("/{norm_rel}"))
    }

    fn find_endpoint_at_caret(endpoints: &[ApiEndpoint], editor_path: &str, caret_line: u32) -> Option<ApiEndpoint> {
        let mut best: Option<&ApiEndpoint> = None;
        for ep in endpoints {
            if Self::same_file(ep, editor_path) && ep.line <= caret_line + 1 {
                if best.is_none_or(|b| ep.line >= b.line) {
                    best = Some(ep);
                }
            }
        }
        best.cloned()
            .or_else(|| endpoints.iter().find(|e| Self::same_file(e, editor_path)).cloned())
    }

    fn find_endpoint_from_gutter_arg(endpoints: &[ApiEndpoint], arg: &str) -> Option<ApiEndpoint> {
        let v: Value = serde_json::from_str(arg).ok()?;
        let path = v.get("path").and_then(Value::as_str)?;
        let line = v.get("line").and_then(Value::as_u64).unwrap_or(0) as u32;
        let http_method = v.get("httpMethod").and_then(Value::as_str);
        let ep_path = v.get("endpointPath").and_then(Value::as_str);

        if let Some(exact) = endpoints.iter().find(|e| Self::same_file(e, path) && e.line == line) {
            return Some(exact.clone());
        }
        if let (Some(hm), Some(ep_p)) = (http_method, ep_path)
            && let Some(by_route) = endpoints
                .iter()
                .find(|e| Self::same_file(e, path) && e.http_method == hm && e.path == ep_p)
        {
            return Some(by_route.clone());
        }
        Self::find_endpoint_at_caret(endpoints, path, line)
    }
}

impl Plugin for RestfulBox {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        let opts = SubscriptionOptions::new([
            "**/*.java",
            "**/*.kt",
            "**/pom.xml",
            "**/application*.yml",
            "**/application*.yaml",
            "**/application*.properties",
        ])
        .with_debounce_ms(800);
        let _ = host::subscribe_paths_with_options(EventKind::FilesChanged.name(), &opts);
        let _ = host::subscribe(EventKind::FileSaved);
        let _ = host::subscribe(EventKind::SettingsChanged);
        let _ = host::subscribe(EventKind::ProjectClosed);
        Ok(())
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        match id {
            "open-panel" => {
                host::reveal_view(VIEW_ID)?;
                if let Some(proj) = self.active_project(ctx) {
                    let _ = self.post_init(&proj, false);
                }
                Ok(None)
            }
            "refresh" => {
                let proj = self.active_project(ctx).ok_or_else(|| Error::NotFound("当前没有打开的项目".into()))?;
                let scan = self.get_or_scan(&proj, true)?;
                let count = scan.endpoints.len();
                let _ = self.post_init(&proj, false);
                Ok(Some(format!("RestfulBox 已刷新：共发现 {count} 个接口")))
            }
            "open-current-method" => {
                let proj = self.active_project(ctx).ok_or_else(|| Error::NotFound("当前没有打开的项目".into()))?;
                let mut scan = self.get_or_scan(&proj, false)?;
                let mut ep = arg.and_then(|raw| Self::find_endpoint_from_gutter_arg(&scan.endpoints, raw));
                if ep.is_none()
                    && let Some(editor) = ctx.editor()
                {
                    let line = editor.selections()?.first().map_or(0, |r| r.start.line);
                    ep = Self::find_endpoint_at_caret(&scan.endpoints, &editor.path(), line);
                }
                if ep.is_none() {
                    scan = self.get_or_scan(&proj, true)?;
                    ep = arg.and_then(|raw| Self::find_endpoint_from_gutter_arg(&scan.endpoints, raw));
                    if ep.is_none()
                        && let Some(editor) = ctx.editor()
                    {
                        let line = editor.selections()?.first().map_or(0, |r| r.start.line);
                        ep = Self::find_endpoint_at_caret(&scan.endpoints, &editor.path(), line);
                    }
                }
                let ep = ep.ok_or_else(|| Error::NotFound("当前光标位置未识别到接口方法".into()))?;

                self.pending_select_id = Some(ep.id.clone());
                host::reveal_view(VIEW_ID)?;
                let msg = json!({ "op": "selectEndpoint", "endpointId": ep.id }).to_string();
                let _ = host::post_view_message(VIEW_ID, &msg);
                Ok(None)
            }
            "copy-url" => {
                let editor = ctx.editor().ok_or_else(|| Error::Invalid("当前没有打开的编辑器".into()))?;
                let proj = self.active_project(ctx).ok_or_else(|| Error::NotFound("当前没有打开的项目".into()))?;
                let scan = self.get_or_scan(&proj, false)?;
                let line = editor.selections()?.first().map_or(0, |r| r.start.line);
                let ep = Self::find_endpoint_at_caret(&scan.endpoints, &editor.path(), line)
                    .ok_or_else(|| Error::NotFound("当前光标位置未识别到接口方法".into()))?;
                let url = format!("{}{}", ep.base_url.trim_end_matches('/'), ep.path);
                host::copy_to_clipboard(&url)?;
                host::notify(NotificationLevel::Info, "RestfulBox", &format!("已复制 URL: {url}"));
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("unknown command: {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        let mut should_refresh = false;
        for ev in events {
            match ev {
                Event::FilesChanged(batch) => {
                    if let Some(root) = &batch.project {
                        self.last_generations.remove(root);
                    } else {
                        self.last_generations.clear();
                    }
                    should_refresh = true;
                }
                Event::FileSaved(_) => {
                    self.last_generations.clear();
                    should_refresh = true;
                }
                Event::Other { kind, .. } if kind == "settings-changed" => {
                    self.last_generations.clear();
                    should_refresh = true;
                }
                Event::ProjectClosed(root) => {
                    self.scans.remove(root);
                    self.last_generations.remove(root);
                }
                _ => {}
            }
        }
        if should_refresh && let Some(proj) = self.active_project(ctx) {
            let _ = self.post_init(&proj, true);
        }
    }
}

impl Views for RestfulBox {
    fn render(&mut self, view: &str, _viewport: Option<Viewport>, _ctx: &Invocation) -> Result<View, Error> {
        if view != VIEW_ID {
            return Err(Error::NotFound(view.into()));
        }
        Ok(View::message("RestfulBox"))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != VIEW_ID {
            return Err(Error::NotFound(view.into()));
        }
        let ViewEvent::Message(raw) = event else {
            return Ok(());
        };
        let v: Value = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return Ok(()),
        };
        let op = v.get("op").and_then(Value::as_str).unwrap_or("");
        match op {
            "ready" => {
                if let Some(proj) = self.active_project(ctx) {
                    self.post_init(&proj, false)?;
                    self.pending_select_id = None;
                }
            }
            "refresh" => {
                if let Some(proj) = self.active_project(ctx) {
                    self.post_init(&proj, true)?;
                }
            }
            "openLocation" => {
                if let Some(path) = v.get("path").and_then(Value::as_str) {
                    let line = v.get("line").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let col = v.get("column").and_then(Value::as_u64).unwrap_or(0) as u32;
                    host::open_location(path, line, col)?;
                }
            }
            "sendRequest" => {
                if let Ok(req) = serde_json::from_value::<ProxyRequest>(v) {
                    let resp = http_client::execute_request(req, Self::request_timeout_ms());
                    if let Ok(msg) = serde_json::to_string(&resp) {
                        let _ = host::post_view_message(VIEW_ID, &msg);
                    }
                }
            }
            "saveState" => {
                if let (Some(root), Some(state)) = (
                    v.get("projectRoot").and_then(Value::as_str),
                    v.get("state"),
                ) {
                    Self::save_ui_state(root, state);
                }
            }
            "openSettings" => {
                let _ = host::open_settings(None);
            }
            "openPermissions" => {
                let _ = host::open_permissions();
            }
            "clearPendingSelect" => {
                self.pending_select_id = None;
            }
            "exportApis" => {
                if let Some(proj) = self.active_project(ctx)
                    && let Ok(scan) = self.get_or_scan(&proj, false)
                    && let Some(opts_val) = v.get("options")
                    && let Ok(opts) = serde_json::from_value::<ExportOptions>(opts_val.clone())
                {
                    let copy_only = v.get("copyOnly").and_then(Value::as_bool).unwrap_or(false);
                    let payload = match export_endpoints(&scan.endpoints, &opts) {
                        Ok(out) => json!({
                            "op": "exportResult",
                            "ok": true,
                            "copyOnly": copy_only,
                            "filename": out.filename,
                            "content": out.content,
                            "exportedCount": out.exported_count,
                        }),
                        Err(err) => json!({
                            "op": "exportResult",
                            "ok": false,
                            "copyOnly": copy_only,
                            "exportedCount": 0,
                            "error": err,
                        }),
                    };
                    if let Ok(msg) = serde_json::to_string(&payload) {
                        let _ = host::post_view_message(VIEW_ID, &msg);
                    }
                }
            }
            "syncApis" => {
                if let Some(proj) = self.active_project(ctx)
                    && let Ok(scan) = self.get_or_scan(&proj, false)
                    && let Some(req_val) = v.get("config")
                    && let Ok(req) = serde_json::from_value::<SyncRequest>(req_val.clone())
                {
                    let project_name = v
                        .get("projectName")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&scan.project_name);
                    let resp = execute_sync(
                        &scan.endpoints,
                        project_name,
                        &req,
                        Self::request_timeout_ms(),
                    );
                    if let Ok(msg) = serde_json::to_string(&resp) {
                        let _ = host::post_view_message(VIEW_ID, &msg);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl SearchProvider for RestfulBox {
    fn search(&mut self, category: &str, query: &str, limit: u32, ctx: &Invocation) -> Result<SearchPage, Error> {
        if category != SEARCH_CATEGORY_APIS {
            return Ok(SearchPage::default());
        }
        let Some(proj) = self.active_project(ctx) else {
            return Ok(SearchPage::default());
        };
        let scan = self.get_or_scan(&proj, false)?;
        Ok(search::search_endpoints(&scan.endpoints, query, limit as usize))
    }
}

impl LanguageFeatures for RestfulBox {
    fn gutter_actions(&mut self, doc: &ProviderDoc) -> Vec<GutterAction> {
        let eps = scanner::parse_document_endpoints(&doc.path, &doc.text);
        let mut seen_lines = Vec::new();
        eps.into_iter()
            .filter(|ep| {
                if seen_lines.contains(&ep.line) {
                    false
                } else {
                    seen_lines.push(ep.line);
                    true
                }
            })
            .map(|ep| {
                let tooltip = if ep.summary.is_empty() {
                    format!("单击跳转到 RestfulBox 接口树: [{}] {}", ep.http_method, ep.path)
                } else {
                    format!(
                        "单击跳转到 RestfulBox 接口树: [{}] {} ({})",
                        ep.http_method, ep.path, ep.summary
                    )
                };
                let arg = json!({
                    "path": doc.path,
                    "line": ep.line,
                    "httpMethod": ep.http_method,
                    "endpointPath": ep.path,
                })
                .to_string();
                GutterAction {
                    line: ep.line,
                    icon: Some("icons/gutter-send.svg".into()),
                    tooltip,
                    command: "open-current-method".into(),
                    argument: Some(arg),
                }
            })
            .collect()
    }
}

register_plugin!(RestfulBox, views, search, language_features);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;

    #[test]
    fn search_works_with_mock_host() {
        let host = MockHost::install();
        host.set_project_root(Some("/proj"));
        host.add_file(
            "/proj/pom.xml",
            "<project><artifactId>ruoyi-modules-openapi</artifactId></project>",
        );
        host.add_file(
            "/proj/src/main/java/com/demo/TokenController.java",
            r#"
package com.demo;
@RestController
@RequestMapping("/external/heatstation/users")
public class TokenController {
    /**
     * 接收取 Token 请求，转给目标系统
     */
    @PostMapping("/getTargetSystemToken")
    public String getTargetSystemToken(@RequestBody TokenDto dto) { return "ok"; }
}
"#,
        );
        host.add_file(
            "/proj/src/main/java/com/demo/TokenDto.java",
            "package com.demo;\npublic class TokenDto { private String appId; }\n",
        );

        let mut plugin = RestfulBox::default();
        let page = plugin
            .search(SEARCH_CATEGORY_APIS, "getTargetSystemToken", 20, &host.invocation())
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert!(page.items[0].title.contains("接收取 Token 请求，转给目标系统"));
        assert!(page.items[0].title.contains("/external/heatstation/users/getTargetSystemToken"));
        assert!(page.items[0].description.as_deref().unwrap().contains("ruoyi-modules-openapi"));
    }

    #[test]
    fn gutter_actions_jump_to_matching_endpoint() {
        let host = MockHost::install();
        host.set_project_root(Some("/proj"));
        host.add_file("/proj/pom.xml", "<project><artifactId>ruoyi-csm</artifactId></project>");
        let ctrl_src = r#"package com.ruoyi.csm.controller;
@RestController
@RequestMapping("/system/callBlacklistSet")
public class CallBlacklistSetController {
    @Operation(summary = "分页查询列表")
    @GetMapping("/page")
    public String page() { return "ok"; }

    @Operation(summary = "详情")
    @GetMapping("/{id}")
    public String detail() { return "ok"; }
}
"#;
        host.add_file("/proj/src/main/java/com/ruoyi/csm/controller/CallBlacklistSetController.java", ctrl_src);

        let mut plugin = RestfulBox::default();
        let doc = ProviderDoc {
            path: "/proj/src/main/java/com/ruoyi/csm/controller/CallBlacklistSetController.java".into(),
            language: "java".into(),
            version: 1,
            text: ctrl_src.into(),
        };
        let actions = plugin.gutter_actions(&doc);
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].command, "open-current-method");
        assert!(actions[0].tooltip.contains("/system/callBlacklistSet/page"));
        assert_eq!(actions[0].icon.as_deref(), Some("icons/gutter-send.svg"));

        plugin
            .run_command("open-current-method", &host.invocation(), actions[1].argument.as_deref())
            .unwrap();
        assert!(
            plugin
                .pending_select_id
                .as_deref()
                .is_some_and(|id| id.contains("/system/callBlacklistSet/{id}")),
            "unexpected pending_select_id: {:?}",
            plugin.pending_select_id
        );
    }

    fn resolve_openapi_operation_url(doc: &Value, path_key: &str, method: &str) -> String {
        let op = &doc["paths"][path_key][method];
        let server_url = op["servers"][0]["url"]
            .as_str()
            .or_else(|| doc["servers"][0]["url"].as_str())
            .unwrap_or("");
        format!("{}{}", server_url.trim_end_matches('/'), path_key)
    }

    #[test]
    fn public_export_and_sync_reject_two_module_same_route_collisions() {
        let host = MockHost::install();
        let fetched = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fetched_flag = fetched.clone();
        host.on_fetch(move |_| {
            fetched_flag.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(openidea_plugin::HttpResponse {
                status: 200,
                headers: vec![],
                body: b"{}".to_vec(),
            })
        });

        host.set_project_root(Some("/multi"));
        host.add_file(
            "/multi/pom.xml",
            "<project><modules><module>service-a</module><module>service-b</module></modules></project>",
        );
        host.add_file("/multi/service-a/pom.xml", "<project><artifactId>service-a</artifactId></project>");
        host.add_file("/multi/service-b/pom.xml", "<project><artifactId>service-b</artifactId></project>");
        host.add_file(
            "/multi/service-a/src/main/java/com/a/AController.java",
            "package com.a;\n@RestController\npublic class AController {\n    @GetMapping(\"/ping\")\n    public String pingA() { return \"a\"; }\n}\n",
        );
        host.add_file(
            "/multi/service-b/src/main/java/com/b/BController.java",
            "package com.b;\n@RestController\npublic class BController {\n    @GetMapping(\"/ping\")\n    public String pingB() { return \"b\"; }\n}\n",
        );

        let mut plugin = RestfulBox::default();
        let export_evt = json!({
            "op": "exportApis",
            "copyOnly": false,
            "options": {
                "target": "openapi",
                "projectName": "multi-demo",
                "filterNonHttp": true,
                "appendBaseUrl": false,
                "prefixOnly": false
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(export_evt.to_string()), &host.invocation())
            .unwrap();

        let msgs = host.view_messages();
        let last_export: Value = serde_json::from_str(&msgs.last().unwrap().1).unwrap();
        assert_eq!(last_export["op"], "exportResult");
        assert_eq!(last_export["ok"], false);
        assert_eq!(last_export["exportedCount"], 0);
        let err = last_export["error"].as_str().unwrap();
        assert!(err.contains("/ping"), "expected path in error: {err}");
        assert!(err.contains("AController#pingA") && err.contains("BController#pingB"), "expected both controllers in error: {err}");

        let sync_evt = json!({
            "op": "syncApis",
            "projectName": "multi-demo",
            "config": {
                "platform": "apifox",
                "serverUrl": "https://api.apifox.com",
                "projectId": "123",
                "token": "secret",
                "appendBaseUrl": false,
                "prefixOnly": false
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(sync_evt.to_string()), &host.invocation())
            .unwrap();

        assert!(!fetched.load(std::sync::atomic::Ordering::SeqCst), "sync must fail before sending HTTP request");
        let msgs = host.view_messages();
        let last_sync: Value = serde_json::from_str(&msgs.last().unwrap().1).unwrap();
        assert_eq!(last_sync["op"], "syncResult");
        assert_eq!(last_sync["ok"], false);
        assert_eq!(last_sync["syncedCount"], 0);
        assert!(last_sync["message"].as_str().unwrap().contains("/ping"));
    }

    #[test]
    fn public_export_preserves_distinct_service_prefixes_and_per_op_servers() {
        let host = MockHost::install();
        host.set_project_root(Some("/multi2"));
        host.add_file(
            "/multi2/pom.xml",
            "<project><modules><module>service-a</module><module>service-b</module></modules></project>",
        );
        host.add_file("/multi2/service-a/pom.xml", "<project><artifactId>service-a</artifactId></project>");
        host.add_file(
            "/multi2/service-a/src/main/resources/application.yml",
            "server:\n  port: 8081\n  servlet:\n    context-path: /service-a\n",
        );
        host.add_file(
            "/multi2/service-a/src/main/java/com/a/AController.java",
            "package com.a;\n@RestController\npublic class AController {\n    @GetMapping(\"/ping\")\n    public String pingA() { return \"a\"; }\n}\n",
        );
        host.add_file("/multi2/service-b/pom.xml", "<project><artifactId>service-b</artifactId></project>");
        host.add_file(
            "/multi2/service-b/src/main/resources/application.yml",
            "server:\n  port: 8082\n  servlet:\n    context-path: /service-b\n",
        );
        host.add_file(
            "/multi2/service-b/src/main/java/com/b/BController.java",
            "package com.b;\n@RestController\npublic class BController {\n    @GetMapping(\"/ping\")\n    public String pingB() { return \"b\"; }\n}\n",
        );

        let mut plugin = RestfulBox::default();
        let export_evt = json!({
            "op": "exportApis",
            "copyOnly": false,
            "options": {
                "target": "openapi",
                "projectName": "multi-prefix",
                "filterNonHttp": true,
                "appendBaseUrl": true,
                "prefixOnly": true
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(export_evt.to_string()), &host.invocation())
            .unwrap();

        let msgs = host.view_messages();
        let res: Value = serde_json::from_str(&msgs.last().unwrap().1).unwrap();
        assert_eq!(res["ok"], true);
        assert_eq!(res["exportedCount"], 2);

        let doc: Value = serde_json::from_str(res["content"].as_str().unwrap()).unwrap();
        assert_eq!(
            resolve_openapi_operation_url(&doc, "/service-a/ping", "get"),
            "http://localhost:8081/service-a/ping"
        );
        assert_eq!(
            resolve_openapi_operation_url(&doc, "/service-b/ping", "get"),
            "http://localhost:8082/service-b/ping"
        );
    }

    #[test]
    fn public_export_applies_context_prefix_once_under_prefix_only() {
        let host = MockHost::install();
        host.set_project_root(Some("/svc"));
        host.add_file("/svc/pom.xml", "<project><artifactId>svc</artifactId></project>");
        host.add_file(
            "/svc/src/main/resources/application.yml",
            "server:\n  port: 8081\n  servlet:\n    context-path: /api\n",
        );
        host.add_file(
            "/svc/src/main/java/com/demo/PingController.java",
            "package com.demo;\n@RestController\npublic class PingController {\n    @GetMapping(\"/ping\")\n    public String ping() { return \"ok\"; }\n}\n",
        );

        let mut plugin = RestfulBox::default();
        let evt_prefix = json!({
            "op": "exportApis",
            "copyOnly": false,
            "options": {
                "target": "openapi",
                "projectName": "svc",
                "filterNonHttp": true,
                "appendBaseUrl": true,
                "prefixOnly": true
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(evt_prefix.to_string()), &host.invocation())
            .unwrap();

        let msgs = host.view_messages();
        let res: Value = serde_json::from_str(&msgs.last().unwrap().1).unwrap();
        assert_eq!(res["ok"], true);
        let doc: Value = serde_json::from_str(res["content"].as_str().unwrap()).unwrap();
        assert_eq!(doc["openapi"], "3.0.3");
        assert_eq!(doc["servers"][0]["url"], "http://localhost:8081");
        assert!(doc["paths"]["/api/ping"]["get"].is_object());
        assert!(doc["paths"].get("/ping").is_none());
        assert_eq!(
            resolve_openapi_operation_url(&doc, "/api/ping", "get"),
            "http://localhost:8081/api/ping"
        );

        let evt_no_prefix = json!({
            "op": "exportApis",
            "copyOnly": false,
            "options": {
                "target": "openapi",
                "projectName": "svc",
                "filterNonHttp": true,
                "appendBaseUrl": false,
                "prefixOnly": false
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(evt_no_prefix.to_string()), &host.invocation())
            .unwrap();
        let msgs2 = host.view_messages();
        let res2: Value = serde_json::from_str(&msgs2.last().unwrap().1).unwrap();
        let doc2: Value = serde_json::from_str(res2["content"].as_str().unwrap()).unwrap();
        assert_eq!(doc2["servers"][0]["url"], "http://localhost:8081/api");
        assert!(doc2["paths"]["/ping"]["get"].is_object());
        assert_eq!(
            resolve_openapi_operation_url(&doc2, "/ping", "get"),
            "http://localhost:8081/api/ping"
        );

        let evt_env_prefix = json!({
            "op": "exportApis",
            "copyOnly": false,
            "options": {
                "target": "openapi",
                "projectName": "svc",
                "filterNonHttp": true,
                "appendBaseUrl": true,
                "prefixOnly": true,
                "includeEnvs": true,
                "environments": [
                    { "id": "dev", "name": "Dev", "baseUrl": "https://dev.example.com/api" }
                ]
            }
        });
        plugin
            .handle(VIEW_ID, ViewEvent::Message(evt_env_prefix.to_string()), &host.invocation())
            .unwrap();
        let msgs3 = host.view_messages();
        let res3: Value = serde_json::from_str(&msgs3.last().unwrap().1).unwrap();
        let doc3: Value = serde_json::from_str(res3["content"].as_str().unwrap()).unwrap();
        assert_eq!(doc3["servers"][0]["url"], "https://dev.example.com");
        assert_eq!(
            resolve_openapi_operation_url(&doc3, "/api/ping", "get"),
            "https://dev.example.com/api/ping"
        );
    }
}
