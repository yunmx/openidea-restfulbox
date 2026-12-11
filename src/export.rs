use crate::model::{ApiEndpoint, KeyValueItem};
use crate::scanner::join_paths;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ExportTarget {
    Markdown,
    #[serde(rename = "openapi", alias = "OpenAPI")]
    OpenApi,
    Postman,
    Apifox,
    RestfulBox,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum BodyFormat {
    #[default]
    Json,
    Document,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarItem {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub local_value: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub module_base_urls: BTreeMap<String, String>,
    #[serde(default)]
    pub variables: Vec<EnvVarItem>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOptions {
    pub target: ExportTarget,
    #[serde(default)]
    pub project_name: String,
    #[serde(default = "default_true")]
    pub filter_non_http: bool,
    #[serde(default)]
    pub append_base_url: bool,
    #[serde(default)]
    pub prefix_only: bool,
    #[serde(default)]
    pub base_url_override: Option<String>,
    #[serde(default)]
    pub body_format: BodyFormat,
    #[serde(default)]
    pub include_envs: bool,
    #[serde(default)]
    pub include_global_headers: bool,
    #[serde(default)]
    pub environments: Vec<EnvItem>,
    #[serde(default)]
    pub global_headers: Vec<KeyValueItem>,
    #[serde(default)]
    pub endpoint_ids: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportOutput {
    pub filename: String,
    pub content: String,
    pub exported_count: usize,
}

fn default_true() -> bool {
    true
}

pub fn select_endpoints<'a>(
    all: &'a [ApiEndpoint],
    endpoint_ids: Option<&[String]>,
    filter_non_http: bool,
) -> Vec<&'a ApiEndpoint> {
    let id_set: Option<BTreeSet<&str>> =
        endpoint_ids.map(|ids| ids.iter().map(String::as_str).collect());
    all.iter()
        .filter(|ep| {
            if let Some(ref set) = id_set
                && !set.contains(ep.id.as_str())
            {
                return false;
            }
            if filter_non_http && !is_http_endpoint(ep) {
                return false;
            }
            true
        })
        .collect()
}

pub fn is_http_endpoint(ep: &ApiEndpoint) -> bool {
    let method = ep.http_method.trim().to_ascii_uppercase();
    let ok_method = matches!(
        method.as_str(),
        "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS" | "TRACE"
    );
    if !ok_method {
        return false;
    }
    let lower_path = ep.path.trim().to_ascii_lowercase();
    !(lower_path.starts_with("ws://")
        || lower_path.starts_with("wss://")
        || lower_path.starts_with("grpc://")
        || lower_path.starts_with("dubbo://")
        || lower_path.starts_with("tcp://"))
}

pub fn effective_base_url<'a>(ep: &'a ApiEndpoint, base_url_override: Option<&'a str>) -> &'a str {
    if let Some(ov) = base_url_override {
        let trimmed = ov.trim();
        if !trimmed.is_empty() {
            return trimmed.trim_end_matches('/');
        }
    }
    ep.base_url.trim().trim_end_matches('/')
}

pub fn split_origin_and_prefix(base: &str) -> (String, String) {
    let trimmed = base.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    if let Some(scheme_end) = trimmed.find("://") {
        let after_scheme = &trimmed[scheme_end + 3..];
        if let Some(slash) = after_scheme.find('/') {
            let split_at = scheme_end + 3 + slash;
            return (trimmed[..split_at].to_owned(), trimmed[split_at..].to_owned());
        }
        return (trimmed.to_owned(), String::new());
    }
    if trimmed.starts_with('/') {
        (String::new(), trimmed.to_owned())
    } else {
        (trimmed.to_owned(), String::new())
    }
}

pub fn extract_url_prefix(base: &str) -> String {
    split_origin_and_prefix(base).1
}

pub fn format_endpoint_path(
    ep: &ApiEndpoint,
    append_base_url: bool,
    prefix_only: bool,
    base_url_override: Option<&str>,
) -> String {
    let normalized_ep = if ep.path.starts_with('/') {
        ep.path.clone()
    } else {
        format!("/{}", ep.path)
    };
    if !append_base_url {
        return normalized_ep;
    }
    let base = effective_base_url(ep, base_url_override);
    if base.is_empty() {
        return normalized_ep;
    }
    if prefix_only {
        let prefix = extract_url_prefix(base);
        if prefix.is_empty() {
            normalized_ep
        } else {
            join_paths(&prefix, &normalized_ep)
        }
    } else {
        format!("{base}{normalized_ep}")
    }
}

pub fn export_endpoints(all: &[ApiEndpoint], opts: &ExportOptions) -> Result<ExportOutput, String> {
    let project = if opts.project_name.trim().is_empty() {
        "restfulbox-project".to_owned()
    } else {
        opts.project_name.trim().to_owned()
    };
    let safe_name = sanitize_filename(&project);
    let selected = select_endpoints(all, opts.endpoint_ids.as_deref(), opts.filter_non_http);
    let exported_count = selected.len();

    let (ext, content) = match opts.target {
        ExportTarget::Markdown => ("md", build_markdown(&selected, &project, opts)),
        ExportTarget::OpenApi | ExportTarget::Apifox => {
            let is_apifox = opts.target == ExportTarget::Apifox;
            let val = try_build_openapi_value(
                &selected,
                &project,
                opts.append_base_url,
                opts.prefix_only,
                opts.base_url_override.as_deref(),
                opts.body_format,
                &opts.environments,
                &opts.global_headers,
                opts.include_envs,
                opts.include_global_headers,
                is_apifox,
                None,
            )?;
            (
                if is_apifox { "apifox.openapi.json" } else { "openapi.json" },
                serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".into()),
            )
        }
        ExportTarget::Postman => (
            "postman_collection.json",
            serde_json::to_string_pretty(&build_postman_value(&selected, &project, opts))
                .unwrap_or_else(|_| "{}".into()),
        ),
        ExportTarget::RestfulBox => (
            "restfulbox.json",
            serde_json::to_string_pretty(&build_restfulbox_value(&selected, &project, opts))
                .unwrap_or_else(|_| "{}".into()),
        ),
    };

    Ok(ExportOutput {
        filename: format!("{safe_name}.{ext}"),
        content,
        exported_count,
    })
}

fn sanitize_filename(name: &str) -> String {
    let out: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "restfulbox-export".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn controller_label(ep: &ApiEndpoint) -> String {
    if !ep.controller_summary.trim().is_empty() {
        ep.controller_summary.trim().to_owned()
    } else if !ep.controller.trim().is_empty() {
        ep.controller.trim().to_owned()
    } else {
        "Default".to_owned()
    }
}

fn merged_headers(ep: &ApiEndpoint, opts_headers: &[KeyValueItem], include_global: bool) -> Vec<KeyValueItem> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for h in &ep.headers {
        if h.enabled && !h.key.trim().is_empty() {
            seen.insert(h.key.trim().to_ascii_lowercase());
            out.push(h.clone());
        }
    }
    if include_global {
        for h in opts_headers {
            if h.enabled && !h.key.trim().is_empty() {
                let lower = h.key.trim().to_ascii_lowercase();
                if seen.insert(lower) {
                    out.push(h.clone());
                }
            }
        }
    }
    out
}

fn group_by_module_and_ctrl<'a>(
    selected: &[&'a ApiEndpoint],
    with_controller_suffix: bool,
) -> BTreeMap<&'a str, BTreeMap<String, Vec<&'a ApiEndpoint>>> {
    let mut grouped: BTreeMap<&'a str, BTreeMap<String, Vec<&'a ApiEndpoint>>> = BTreeMap::new();
    for &ep in selected {
        let mod_name = if ep.module.trim().is_empty() { "root" } else { ep.module.as_str() };
        let label = controller_label(ep);
        let ctrl_key = if with_controller_suffix {
            format!("{label}::{}", ep.controller)
        } else {
            label
        };
        grouped.entry(mod_name).or_default().entry(ctrl_key).or_default().push(ep);
    }
    grouped
}

fn push_md_param_rows(md: &mut String, params: &[KeyValueItem], loc: &str) {
    for p in params {
        md.push_str(&format!(
            "| `{}` | {loc} | `{}` | {} |\n",
            esc_md(&p.key),
            esc_md(&p.value),
            esc_md(&p.description)
        ));
    }
}

fn make_openapi_param(item: &KeyValueItem, location: &str, required: bool) -> Value {
    let mut obj = json!({
        "name": item.key,
        "in": location,
        "required": required,
        "schema": { "type": "string" },
        "example": item.value,
    });
    if !item.description.trim().is_empty()
        && let Value::Object(ref mut m) = obj
    {
        m.insert("description".into(), Value::String(item.description.clone()));
    }
    obj
}

fn build_markdown(selected: &[&ApiEndpoint], project: &str, opts: &ExportOptions) -> String {
    let mut md = String::new();
    md.push_str(&format!("# {project} 接口文档\n\n"));
    md.push_str(&format!("- 导出接口数：**{}**\n\n", selected.len()));

    if opts.include_envs && !opts.environments.is_empty() {
        md.push_str("## 环境配置\n\n");
        md.push_str("| 环境名称 | Base URL |\n| --- | --- |\n");
        for env in &opts.environments {
            let base = if env.base_url.trim().is_empty() {
                "(自动探测项目配置)"
            } else {
                env.base_url.trim()
            };
            md.push_str(&format!("| {} | `{}` |\n", esc_md(&env.name), esc_md(base)));
        }
        md.push('\n');
    }

    if opts.include_global_headers {
        let active: Vec<&KeyValueItem> = opts
            .global_headers
            .iter()
            .filter(|h| h.enabled && !h.key.trim().is_empty())
            .collect();
        if !active.is_empty() {
            md.push_str("## 全局请求头\n\n");
            md.push_str("| Header | Value |\n| --- | --- |\n");
            for h in active {
                md.push_str(&format!("| `{}` | `{}` |\n", esc_md(&h.key), esc_md(&h.value)));
            }
            md.push('\n');
        }
    }

    let grouped = group_by_module_and_ctrl(selected, true);

    for (mod_name, ctrls) in grouped {
        md.push_str(&format!("## 模块：{mod_name}\n\n"));
        for (ctrl_key, eps) in ctrls {
            let first = eps[0];
            let label = controller_label(first);
            let title = if label != first.controller && !first.controller.is_empty() {
                format!("{label} ({})", first.controller)
            } else {
                ctrl_key.split("::").next().unwrap_or("Controller").to_owned()
            };
            md.push_str(&format!("### {title}\n\n"));

            for ep in eps {
                let display_path = format_endpoint_path(
                    ep,
                    opts.append_base_url,
                    opts.prefix_only,
                    opts.base_url_override.as_deref(),
                );
                let ep_title = if !ep.summary.trim().is_empty() {
                    ep.summary.trim()
                } else {
                    ep.method_name.as_str()
                };
                md.push_str(&format!(
                    "#### {ep_title}\n\n- 请求方式：`{}`\n- 接口地址：`{}`\n- 源码位置：`{}:{}`\n\n",
                    ep.http_method,
                    display_path,
                    ep.rel_path,
                    ep.line + 1
                ));

                if !ep.path_params.is_empty() || !ep.query_params.is_empty() {
                    md.push_str("**请求参数**\n\n| 参数名 | 位置 | 默认值 | 说明 |\n| --- | --- | --- | --- |\n");
                    push_md_param_rows(&mut md, &ep.path_params, "Path");
                    push_md_param_rows(&mut md, &ep.query_params, "Query");
                    md.push('\n');
                }

                let hdrs = merged_headers(ep, &opts.global_headers, opts.include_global_headers);
                if !hdrs.is_empty() {
                    md.push_str("**请求头**\n\n| Header | Value |\n| --- | --- |\n");
                    for h in hdrs {
                        md.push_str(&format!("| `{}` | `{}` |\n", esc_md(&h.key), esc_md(&h.value)));
                    }
                    md.push('\n');
                }

                if let Some(body) = ep.body_json.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    md.push_str("**请求体 (Body)**\n\n");
                    if opts.body_format == BodyFormat::Document
                        && let Ok(val) = serde_json::from_str::<Value>(body)
                    {
                        let mut rows = Vec::new();
                        flatten_json_doc("", &val, &mut rows);
                        if !rows.is_empty() {
                            md.push_str("| 字段 | 类型 | 示例值 |\n| --- | --- | --- |\n");
                            for (field, ty, sample) in rows {
                                md.push_str(&format!(
                                    "| `{}` | `{}` | `{}` |\n",
                                    esc_md(&field),
                                    esc_md(&ty),
                                    esc_md(&sample)
                                ));
                            }
                            md.push('\n');
                        }
                    }
                    md.push_str(&format!("```json\n{body}\n```\n\n"));
                }
            }
        }
    }

    md
}

fn flatten_json_doc(prefix: &str, val: &Value, rows: &mut Vec<(String, String, String)>) {
    match val {
        Value::Object(map) => {
            if map.is_empty() && !prefix.is_empty() {
                rows.push((prefix.to_owned(), "object".into(), "{}".into()));
                return;
            }
            for (k, v) in map {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                match v {
                    Value::Object(_) | Value::Array(_) => {
                        let ty = if v.is_array() { "array" } else { "object" };
                        rows.push((path.clone(), ty.into(), String::new()));
                        flatten_json_doc(&path, v, rows);
                    }
                    _ => {
                        rows.push((path, json_type_name(v).into(), compact_sample(v)));
                    }
                }
            }
        }
        Value::Array(arr) => {
            if let Some(first) = arr.first() {
                let item_prefix = format!("{prefix}[]");
                flatten_json_doc(&item_prefix, first, rows);
            }
        }
        _ => {
            if !prefix.is_empty() {
                rows.push((prefix.to_owned(), json_type_name(val).into(), compact_sample(val)));
            }
        }
    }
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "integer"
            } else {
                "number"
            }
        }
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn compact_sample(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => v.to_string(),
    }
}

fn esc_md(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

#[allow(clippy::too_many_arguments)]
pub fn try_build_openapi_value(
    selected: &[&ApiEndpoint],
    project: &str,
    append_base_url: bool,
    prefix_only: bool,
    base_url_override: Option<&str>,
    body_format: BodyFormat,
    environments: &[EnvItem],
    global_headers: &[KeyValueItem],
    include_envs: bool,
    include_global_headers: bool,
    apifox_extensions: bool,
    folder_override: Option<&str>,
) -> Result<Value, String> {
    let prefix_in_path = append_base_url && prefix_only;

    struct ResolvedOp<'a> {
        ep: &'a ApiEndpoint,
        raw_path: String,
        method_key: String,
        op_server: String,
        op: Map<String, Value>,
    }

    let mut multi_module_check = BTreeSet::new();
    for ep in selected {
        if !ep.module.trim().is_empty() {
            multi_module_check.insert(ep.module.trim());
        }
    }
    let has_multi_modules = multi_module_check.len() > 1;

    let mut applied_prefixes = BTreeSet::new();
    let mut distinct_op_servers = Vec::new();
    let mut seen_op_servers = BTreeSet::new();
    let mut seen_route_keys: BTreeMap<(String, String), &ApiEndpoint> = BTreeMap::new();
    let mut conflicts = Vec::new();
    let mut tag_set = BTreeMap::new();
    let mut resolved_ops = Vec::with_capacity(selected.len());

    for (idx, ep) in selected.iter().enumerate() {
        let ep_path_norm = if ep.path.starts_with('/') {
            ep.path.clone()
        } else {
            format!("/{}", ep.path)
        };
        let eff_base = effective_base_url(ep, base_url_override);
        let (origin, prefix) = split_origin_and_prefix(eff_base);

        let raw_path = if prefix_in_path && !prefix.is_empty() {
            applied_prefixes.insert(prefix.clone());
            join_paths(&prefix, &ep_path_norm)
        } else {
            ep_path_norm
        };

        let op_server = if prefix_in_path {
            if !origin.is_empty() {
                origin
            } else if !prefix.is_empty() {
                "/".to_owned()
            } else {
                "http://localhost:8080".to_owned()
            }
        } else if eff_base.is_empty() {
            "http://localhost:8080".to_owned()
        } else {
            eff_base.to_owned()
        };

        let method_key = ep.http_method.trim().to_ascii_lowercase();
        let route_key = (raw_path.clone(), method_key.clone());
        if let Some(first_ep) = seen_route_keys.get(&route_key) {
            conflicts.push(format!(
                "{} {}（模块 [{}] {}#{} 与模块 [{}] {}#{}）",
                ep.http_method.trim().to_ascii_uppercase(),
                raw_path,
                first_ep.module,
                first_ep.controller,
                first_ep.method_name,
                ep.module,
                ep.controller,
                ep.method_name,
            ));
            continue;
        }
        seen_route_keys.insert(route_key, *ep);

        if seen_op_servers.insert(op_server.clone()) {
            distinct_op_servers.push(op_server.clone());
        }

        let ctrl_name = controller_label(ep);
        let folder_path = if let Some(custom) = folder_override.map(str::trim).filter(|s| !s.is_empty()) {
            if has_multi_modules && !ep.module.trim().is_empty() {
                format!("{custom}/{}/{}", ep.module.trim(), ctrl_name)
            } else {
                format!("{custom}/{ctrl_name}")
            }
        } else if has_multi_modules && !ep.module.trim().is_empty() {
            format!("{}/{ctrl_name}", ep.module.trim())
        } else {
            ctrl_name.clone()
        };

        tag_set
            .entry(ctrl_name.clone())
            .or_insert_with(|| format!("{} ({})", ep.controller, ep.module));

        let mut params = Vec::new();
        for p in &ep.path_params {
            params.push(make_openapi_param(p, "path", true));
        }
        for q in &ep.query_params {
            params.push(make_openapi_param(q, "query", false));
        }
        for h in merged_headers(ep, global_headers, include_global_headers) {
            if h.key.eq_ignore_ascii_case("content-type") {
                continue;
            }
            params.push(make_openapi_param(&h, "header", false));
        }

        let summary = if !ep.summary.trim().is_empty() {
            ep.summary.trim().to_owned()
        } else {
            ep.method_name.clone()
        };

        let mut op = Map::new();
        op.insert("summary".into(), Value::String(summary));
        op.insert(
            "description".into(),
            Value::String(format!("Controller: {}#{}\nSource: {}:{}", ep.controller, ep.method_name, ep.rel_path, ep.line + 1)),
        );
        op.insert(
            "operationId".into(),
            Value::String(format!("{}_{}_{}", sanitize_filename(&ep.controller), sanitize_filename(&ep.method_name), idx)),
        );
        op.insert("tags".into(), json!([ctrl_name]));
        if apifox_extensions {
            op.insert("x-apifox-folder".into(), Value::String(folder_path));
            op.insert("x-apifox-status".into(), Value::String("developing".into()));
        }
        if !params.is_empty() {
            op.insert("parameters".into(), Value::Array(params));
        }

        if let Some(body) = ep.body_json.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let ct = ep
                .content_type
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("application/json");
            let parsed = serde_json::from_str::<Value>(body).ok();
            let schema = match (&parsed, body_format) {
                (Some(v), BodyFormat::Document) => infer_openapi_schema(v),
                (Some(Value::Array(arr)), BodyFormat::Json) => {
                    let item = arr.first().map(infer_openapi_schema).unwrap_or_else(|| json!({ "type": "object" }));
                    json!({ "type": "array", "items": item })
                }
                _ => json!({ "type": "object" }),
            };
            let example_val = parsed.unwrap_or_else(|| Value::String(body.to_owned()));
            op.insert(
                "requestBody".into(),
                json!({
                    "required": true,
                    "content": {
                        ct: {
                            "schema": schema,
                            "example": example_val
                        }
                    }
                }),
            );
        }

        op.insert(
            "responses".into(),
            json!({
                "200": {
                    "description": "OK"
                }
            }),
        );

        resolved_ops.push(ResolvedOp {
            ep,
            raw_path,
            method_key,
            op_server,
            op,
        });
    }

    if !conflicts.is_empty() {
        return Err(format!(
            "OpenAPI 导出/同步检测到 {} 处同路径同方法冲突（继续操作会导致部分接口被静默覆盖丢失）：{}。建议开启“仅附加服务前缀”以保留模块 context-path、按单个模块筛选导出/同步，或改用 Markdown / Postman / RestfulBox 格式。",
            conflicts.len(),
            conflicts.iter().take(3).cloned().collect::<Vec<_>>().join("；")
        ));
    }

    let mut servers = Vec::new();
    let mut seen_servers = BTreeSet::new();
    if include_envs {
        for env in environments {
            let raw_u = env.base_url.trim().trim_end_matches('/');
            if raw_u.is_empty() {
                continue;
            }
            let normalized_u = if prefix_in_path {
                let (env_origin, env_prefix) = split_origin_and_prefix(raw_u);
                if !env_prefix.is_empty() && applied_prefixes.contains(&env_prefix) {
                    if env_origin.is_empty() {
                        "/".to_owned()
                    } else {
                        env_origin
                    }
                } else {
                    raw_u.to_owned()
                }
            } else {
                raw_u.to_owned()
            };
            if seen_servers.insert(normalized_u.clone()) {
                servers.push(json!({ "url": normalized_u, "description": env.name }));
            }
        }
    }
    let has_env_servers = !servers.is_empty();
    if !has_env_servers {
        if distinct_op_servers.is_empty() {
            servers.push(json!({ "url": "http://localhost:8080" }));
        } else {
            for u in &distinct_op_servers {
                servers.push(json!({ "url": u }));
            }
        }
    }

    let attach_op_servers = !has_env_servers && distinct_op_servers.len() > 1;
    let mut paths: Map<String, Value> = Map::new();
    for mut item in resolved_ops {
        if attach_op_servers {
            let mod_hint = item.ep.module.trim();
            let srv = if mod_hint.is_empty() {
                json!({ "url": item.op_server })
            } else {
                json!({ "url": item.op_server, "description": mod_hint })
            };
            item.op.insert("servers".into(), Value::Array(vec![srv]));
        }
        let path_entry = paths
            .entry(item.raw_path)
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(method_map) = path_entry {
            method_map.insert(item.method_key, Value::Object(item.op));
        }
    }

    let tags: Vec<Value> = tag_set
        .into_iter()
        .map(|(name, desc)| json!({ "name": name, "description": desc }))
        .collect();

    Ok(json!({
        "openapi": "3.0.3",
        "info": {
            "title": project,
            "version": "1.0.0",
            "description": "Exported by RestfulBox for OpenIDEA"
        },
        "servers": servers,
        "tags": tags,
        "paths": Value::Object(paths)
    }))
}

pub fn infer_openapi_schema(val: &Value) -> Value {
    match val {
        Value::Null => json!({ "type": "string", "nullable": true }),
        Value::Bool(b) => json!({ "type": "boolean", "example": b }),
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                json!({ "type": "integer", "example": n })
            } else {
                json!({ "type": "number", "example": n })
            }
        }
        Value::String(s) => json!({ "type": "string", "example": s }),
        Value::Array(arr) => {
            let items = arr
                .first()
                .map(infer_openapi_schema)
                .unwrap_or_else(|| json!({ "type": "object" }));
            json!({ "type": "array", "items": items })
        }
        Value::Object(map) => {
            let mut props = Map::new();
            for (k, v) in map {
                props.insert(k.clone(), infer_openapi_schema(v));
            }
            json!({
                "type": "object",
                "properties": Value::Object(props)
            })
        }
    }
}

fn build_postman_value(selected: &[&ApiEndpoint], project: &str, opts: &ExportOptions) -> Value {
    let by_module = group_by_module_and_ctrl(selected, false);

    let mut module_items = Vec::new();
    for (mod_name, ctrls) in by_module {
        let mut ctrl_items = Vec::new();
        for (ctrl_name, eps) in ctrls {
            let mut req_items = Vec::new();
            for ep in eps {
                let raw_url = if opts.append_base_url {
                    format_endpoint_path(ep, true, opts.prefix_only, opts.base_url_override.as_deref())
                } else {
                    let path = format_endpoint_path(ep, false, false, None);
                    format!("{{{{baseUrl}}}}{path}")
                };

                let hdrs: Vec<Value> = merged_headers(ep, &opts.global_headers, opts.include_global_headers)
                    .into_iter()
                    .map(|h| json!({ "key": h.key, "value": h.value, "type": "text" }))
                    .collect();

                let query: Vec<Value> = ep
                    .query_params
                    .iter()
                    .map(|q| json!({ "key": q.key, "value": q.value, "description": q.description }))
                    .collect();

                let path_segments: Vec<&str> = ep.path.split('/').filter(|s| !s.is_empty()).collect();
                let mut url_obj = Map::new();
                url_obj.insert("raw".into(), Value::String(raw_url));
                if !opts.append_base_url {
                    url_obj.insert("host".into(), json!(["{{baseUrl}}"]));
                }
                url_obj.insert("path".into(), json!(path_segments));
                if !query.is_empty() {
                    url_obj.insert("query".into(), Value::Array(query));
                }

                let mut req = Map::new();
                req.insert("method".into(), Value::String(ep.http_method.clone()));
                req.insert("header".into(), Value::Array(hdrs));
                req.insert("url".into(), Value::Object(url_obj));
                req.insert(
                    "description".into(),
                    Value::String(format!("{}#{}\n{}:{}", ep.controller, ep.method_name, ep.rel_path, ep.line + 1)),
                );

                if let Some(body) = ep.body_json.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    req.insert(
                        "body".into(),
                        json!({
                            "mode": "raw",
                            "raw": body,
                            "options": { "raw": { "language": "json" } }
                        }),
                    );
                }

                let item_name = if !ep.summary.trim().is_empty() {
                    ep.summary.trim().to_owned()
                } else {
                    ep.path.clone()
                };
                req_items.push(json!({
                    "name": item_name,
                    "request": Value::Object(req),
                    "response": []
                }));
            }
            ctrl_items.push(json!({
                "name": ctrl_name,
                "item": req_items
            }));
        }
        module_items.push(json!({
            "name": mod_name,
            "item": ctrl_items
        }));
    }

    let default_var = opts
        .base_url_override
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| selected.first().map(|ep| ep.base_url.as_str()).filter(|s| !s.is_empty()))
        .unwrap_or("http://localhost:8080");

    let mut variables = vec![json!({ "key": "baseUrl", "value": default_var })];
    if opts.include_envs {
        for env in &opts.environments {
            if !env.base_url.trim().is_empty() {
                variables.push(json!({
                    "key": format!("env_{}", sanitize_filename(&env.name)),
                    "value": env.base_url.trim()
                }));
            }
            for v in &env.variables {
                if v.enabled && !v.key.trim().is_empty() {
                    let effective = if !v.local_value.trim().is_empty() {
                        v.local_value.trim()
                    } else {
                        v.value.trim()
                    };
                    variables.push(json!({
                        "key": v.key.trim(),
                        "value": effective,
                        "description": format!("[{}] {}", env.name, v.description)
                    }));
                }
            }
        }
    }

    json!({
        "info": {
            "name": project,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
            "description": "Exported by RestfulBox for OpenIDEA"
        },
        "item": module_items,
        "variable": variables
    })
}

fn build_restfulbox_value(selected: &[&ApiEndpoint], project: &str, opts: &ExportOptions) -> Value {
    let mut eps_out = Vec::with_capacity(selected.len());
    for ep in selected {
        let mut cloned = (*ep).clone();
        cloned.path = format_endpoint_path(
            ep,
            opts.append_base_url,
            opts.prefix_only,
            opts.base_url_override.as_deref(),
        );
        if opts.include_global_headers {
            cloned.headers = merged_headers(ep, &opts.global_headers, true);
        }
        eps_out.push(cloned);
    }
    let mut root = Map::new();
    root.insert("schema".into(), Value::String("restfulbox-export/v1".into()));
    root.insert("projectName".into(), Value::String(project.to_owned()));
    root.insert(
        "bodyFormat".into(),
        Value::String(match opts.body_format {
            BodyFormat::Json => "json".into(),
            BodyFormat::Document => "document".into(),
        }),
    );
    if opts.include_envs {
        root.insert("environments".into(), json!(opts.environments));
    }
    if opts.include_global_headers {
        root.insert("globalHeaders".into(), json!(opts.global_headers));
    }
    root.insert("endpoints".into(), json!(eps_out));
    Value::Object(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_endpoint() -> ApiEndpoint {
        ApiEndpoint {
            id: "mod::Ctrl::list".into(),
            module: "ruoyi-modules-csm".into(),
            controller: "CallBlacklistSetController".into(),
            controller_summary: "通话黑名单设置接口".into(),
            method_name: "page".into(),
            http_method: "POST".into(),
            path: "/system/callBlacklistSet/page".into(),
            summary: "分页查询通话黑名单".into(),
            file_path: "/tmp/CallBlacklistSetController.java".into(),
            rel_path: "src/main/java/CallBlacklistSetController.java".into(),
            line: 10,
            column: 4,
            framework: "Spring MVC".into(),
            base_url: "http://localhost:9201/prod-api".into(),
            path_params: vec![],
            query_params: vec![KeyValueItem {
                key: "pageNum".into(),
                value: "1".into(),
                description: "页码".into(),
                enabled: true,
            }],
            headers: vec![],
            body_json: Some(r#"{"phoneNumber": "", "pageSize": 10}"#.into()),
            content_type: Some("application/json".into()),
        }
    }

    #[test]
    fn test_prefix_and_base_url_formatting() {
        let ep = sample_endpoint();
        assert_eq!(format_endpoint_path(&ep, false, false, None), "/system/callBlacklistSet/page");
        assert_eq!(
            format_endpoint_path(&ep, true, false, None),
            "http://localhost:9201/prod-api/system/callBlacklistSet/page"
        );
        assert_eq!(
            format_endpoint_path(&ep, true, true, None),
            "/prod-api/system/callBlacklistSet/page"
        );
        assert_eq!(
            format_endpoint_path(&ep, true, true, Some("https://api.example.com/v2/")),
            "/v2/system/callBlacklistSet/page"
        );
    }

    #[test]
    fn test_markdown_document_and_json_formats() {
        let ep = sample_endpoint();
        let eps = vec![ep];
        let mut opts = ExportOptions {
            target: ExportTarget::Markdown,
            project_name: "xiaowan".into(),
            filter_non_http: true,
            append_base_url: true,
            prefix_only: true,
            base_url_override: None,
            body_format: BodyFormat::Document,
            include_envs: false,
            include_global_headers: true,
            environments: vec![],
            global_headers: vec![KeyValueItem {
                key: "Authorization".into(),
                value: "Bearer xxx".into(),
                description: String::new(),
                enabled: true,
            }],
            endpoint_ids: None,
        };
        let out = export_endpoints(&eps, &opts).unwrap();
        assert_eq!(out.filename, "xiaowan.md");
        assert_eq!(out.exported_count, 1);
        assert!(out.content.contains("/prod-api/system/callBlacklistSet/page"));
        assert!(out.content.contains("| `phoneNumber` | `string` |"));
        assert!(out.content.contains("| `Authorization` | `Bearer xxx` |"));

        opts.target = ExportTarget::Apifox;
        let apifox = export_endpoints(&eps, &opts).unwrap();
        assert_eq!(apifox.filename, "xiaowan.apifox.openapi.json");
        assert!(apifox.content.contains("x-apifox-folder"));
    }

    #[test]
    fn test_postman_collection_export() {
        let ep = sample_endpoint();
        let eps = vec![ep];
        let opts = ExportOptions {
            target: ExportTarget::Postman,
            project_name: "demo".into(),
            filter_non_http: true,
            append_base_url: false,
            prefix_only: false,
            base_url_override: None,
            body_format: BodyFormat::Json,
            include_envs: true,
            include_global_headers: false,
            environments: vec![EnvItem {
                id: "dev".into(),
                name: "Dev".into(),
                base_url: "https://dev.example.com".into(),
                ..Default::default()
            }],
            global_headers: vec![],
            endpoint_ids: None,
        };
        let out = export_endpoints(&eps, &opts).unwrap();
        assert_eq!(out.filename, "demo.postman_collection.json");
        assert!(out.content.contains("collection/v2.1.0/collection.json"));
        assert!(out.content.contains("通话黑名单设置接口"));
    }
}
