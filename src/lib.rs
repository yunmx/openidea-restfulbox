mod http_client;
mod model;
mod scanner;
mod search;

use http_client::ProxyRequest;
use model::{ApiEndpoint, ProjectScanResult};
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
        format!("restfulbox:scan:{root}")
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
        };
        let json = serde_json::to_string(&payload).map_err(|e| Error::Failed(e.to_string()))?;
        let _ = host::post_view_message(VIEW_ID, &json);
        Ok(())
    }

    fn find_endpoint_at_caret(endpoints: &[ApiEndpoint], editor_path: &str, caret_line: u32) -> Option<ApiEndpoint> {
        let mut best: Option<&ApiEndpoint> = None;
        for ep in endpoints {
            if ep.file_path == editor_path && ep.line <= caret_line + 1 {
                if best.is_none_or(|b| ep.line >= b.line) {
                    best = Some(ep);
                }
            }
        }
        best.cloned().or_else(|| endpoints.iter().find(|e| e.file_path == editor_path).cloned())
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

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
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
                let editor = ctx.editor().ok_or_else(|| Error::Invalid("当前没有打开的编辑器".into()))?;
                let proj = self.active_project(ctx).ok_or_else(|| Error::NotFound("当前没有打开的项目".into()))?;
                let scan = self.get_or_scan(&proj, false)?;
                let line = editor.selections()?.first().map_or(0, |r| r.start.line);
                let ep = Self::find_endpoint_at_caret(&scan.endpoints, &editor.path(), line)
                    .ok_or_else(|| Error::NotFound("当前光标位置未识别到接口方法".into()))?;

                host::reveal_view(VIEW_ID)?;
                let _ = self.post_init(&proj, false);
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

register_plugin!(RestfulBox, views, search);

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
}
