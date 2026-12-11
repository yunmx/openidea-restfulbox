use crate::model::{ApiEndpoint, KeyValueItem, ProjectScanResult};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Debug)]
struct ModuleInfo {
    name: String,
    dir_prefix: String,
    base_url: Option<String>,
}

#[derive(Clone, Debug)]
struct DtoField {
    name: String,
    type_name: String,
    comment: String,
}

#[derive(Clone, Debug, Default)]
struct ImportContext {
    package: String,
    explicit: HashMap<String, String>,
    wildcards: Vec<String>,
}

#[derive(Clone, Debug)]
struct DtoClass {
    imports: ImportContext,
    super_name: Option<String>,
    fields: Vec<DtoField>,
}

#[derive(Default)]
struct DtoIndex {
    by_fqn: HashMap<String, DtoClass>,
}

impl DtoIndex {
    fn insert(&mut self, fqn: String, dto: DtoClass) {
        self.by_fqn.insert(fqn, dto);
    }

    fn resolve(&self, raw_type: &str, ctx: &ImportContext) -> Option<&DtoClass> {
        let base = raw_type
            .split('<')
            .next()
            .unwrap_or(raw_type)
            .trim()
            .trim_end_matches('?');
        if base.is_empty() {
            return None;
        }
        if base.contains('.') {
            if let Some(dto) = self.by_fqn.get(base) {
                return Some(dto);
            }
            if let Some((first, rest)) = base.split_once('.')
                && let Some(mapped) = ctx.explicit.get(first)
            {
                let fqn = format!("{mapped}.{rest}");
                if let Some(dto) = self.by_fqn.get(&fqn) {
                    return Some(dto);
                }
            }
            if !ctx.package.is_empty() {
                let fqn = format!("{}.{base}", ctx.package);
                if let Some(dto) = self.by_fqn.get(&fqn) {
                    return Some(dto);
                }
            }
            return None;
        }

        // 1. Explicit import wins; if imported from an external package not in `by_fqn`, do not borrow another DTO.
        if let Some(fqn) = ctx.explicit.get(base) {
            return self.by_fqn.get(fqn);
        }

        // 2. Same-package lookup.
        let same_pkg = if ctx.package.is_empty() {
            base.to_owned()
        } else {
            format!("{}.{base}", ctx.package)
        };
        if let Some(dto) = self.by_fqn.get(&same_pkg) {
            return Some(dto);
        }

        // 3. Wildcard imports (`import pkg.*;`): resolve only when unambiguous across imported packages.
        let mut matched: Option<&DtoClass> = None;
        for pkg in &ctx.wildcards {
            let candidate = format!("{pkg}.{base}");
            if let Some(dto) = self.by_fqn.get(&candidate) {
                if matched.is_some() {
                    return None;
                }
                matched = Some(dto);
            }
        }
        matched
    }
}

pub fn scan_files(
    project_root: &str,
    project_name: &str,
    default_base_url: &str,
    exclude_tests: bool,
    files: &[(String, String)],
) -> ProjectScanResult {
    let mut modules = discover_modules(project_root, project_name, files);
    let config_urls = discover_config_urls(project_root, files);
    for m in &mut modules {
        if let Some(url) = find_best_url(&m.dir_prefix, &config_urls) {
            m.base_url = Some(url);
        }
    }
    let root_base_url = find_best_url("", &config_urls).unwrap_or_else(|| default_base_url.to_owned());

    // Index DTO / VO / Request / Entity classes keyed by qualified name with package/import context.
    let mut dto_index = DtoIndex::default();
    for (abs_path, content) in files {
        if !is_source_file(abs_path) || is_ignored_path(abs_path, project_root, exclude_tests) {
            continue;
        }
        collect_dtos(content, &mut dto_index);
    }

    let mut endpoints = Vec::new();
    for (abs_path, content) in files {
        if !is_source_file(abs_path) || is_ignored_path(abs_path, project_root, exclude_tests) {
            continue;
        }
        let rel_path = make_rel_path(abs_path, project_root);
        let module_info = match_module(&rel_path, &modules, project_name);
        let base_url = module_info
            .as_ref()
            .and_then(|m| m.base_url.clone())
            .unwrap_or_else(|| root_base_url.clone());
        let module_name = module_info
            .map(|m| m.name)
            .unwrap_or_else(|| fallback_module_name(&rel_path, project_name));

        let mut parsed = parse_source_endpoints(
            abs_path,
            &rel_path,
            &module_name,
            &base_url,
            content,
            &dto_index,
        );
        endpoints.append(&mut parsed);
    }

    endpoints.sort_by(|a, b| {
        a.module
            .cmp(&b.module)
            .then_with(|| a.controller.cmp(&b.controller))
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.path.cmp(&b.path))
    });

    let module_set: BTreeSet<String> = endpoints.iter().map(|e| e.module.clone()).collect();
    ProjectScanResult {
        project_root: project_root.to_owned(),
        project_name: project_name.to_owned(),
        default_base_url: root_base_url,
        endpoints,
        modules: module_set.into_iter().collect(),
        elapsed_ms: 0,
    }
}

fn is_source_file(path: &str) -> bool {
    path.ends_with(".java") || path.ends_with(".kt")
}

fn is_ignored_path(abs_path: &str, root: &str, exclude_tests: bool) -> bool {
    let rel = make_rel_path(abs_path, root);
    let norm = rel.replace('\\', "/");
    if norm.contains("/target/")
        || norm.starts_with("target/")
        || norm.contains("/build/")
        || norm.starts_with("build/")
        || norm.contains("/node_modules/")
        || norm.starts_with("node_modules/")
        || norm.contains("/.git/")
    {
        return true;
    }
    if exclude_tests
        && (norm.contains("/src/test/")
            || norm.starts_with("src/test/")
            || norm.starts_with("tests/")
            || norm.contains("/tests/"))
    {
        return true;
    }
    false
}

fn make_rel_path(abs_path: &str, root: &str) -> String {
    let clean_root = root.trim_end_matches(['/', '\\']);
    if let Some(rest) = abs_path.strip_prefix(clean_root) {
        rest.trim_start_matches(['/', '\\']).to_owned()
    } else {
        abs_path.to_owned()
    }
}

fn discover_modules(root: &str, project_name: &str, files: &[(String, String)]) -> Vec<ModuleInfo> {
    let mut modules = Vec::new();
    for (abs_path, content) in files {
        let rel = make_rel_path(abs_path, root).replace('\\', "/");
        if rel == "pom.xml" || rel.ends_with("/pom.xml") {
            let dir_prefix = rel
                .strip_suffix("pom.xml")
                .unwrap_or("")
                .trim_end_matches('/')
                .to_owned();
            let name = extract_pom_artifact_id(content).unwrap_or_else(|| {
                dir_prefix
                    .rsplit('/')
                    .next()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(project_name)
                    .to_owned()
            });
            modules.push(ModuleInfo { name, dir_prefix, base_url: None });
        } else if rel == "settings.gradle" || rel == "settings.gradle.kts" {
            for inc in extract_gradle_includes(content) {
                let dir_prefix = inc.trim_start_matches(':').replace(':', "/");
                let name = dir_prefix
                    .rsplit('/')
                    .next()
                    .unwrap_or(&dir_prefix)
                    .to_owned();
                modules.push(ModuleInfo { name, dir_prefix, base_url: None });
            }
        }
    }
    // Longest dir_prefix first so child modules match before root pom.xml.
    modules.sort_by(|a, b| b.dir_prefix.len().cmp(&a.dir_prefix.len()));
    modules
}

fn match_module(rel_path: &str, modules: &[ModuleInfo], _project_name: &str) -> Option<ModuleInfo> {
    let norm = rel_path.replace('\\', "/");
    for m in modules {
        if m.dir_prefix.is_empty() {
            return Some(m.clone());
        }
        if norm == m.dir_prefix || norm.starts_with(&format!("{}/", m.dir_prefix)) {
            return Some(m.clone());
        }
    }
    None
}

fn fallback_module_name(rel_path: &str, project_name: &str) -> String {
    let norm = rel_path.replace('\\', "/");
    if let Some(pos) = norm.find("/src/") {
        let prefix = &norm[..pos];
        if let Some(last) = prefix.rsplit('/').next()
            && !last.is_empty()
        {
            return last.to_owned();
        }
    }
    project_name.to_owned()
}

fn extract_pom_artifact_id(pom: &str) -> Option<String> {
    // Skip <parent>...</parent> block to read the module's own <artifactId>.
    let stripped = if let (Some(s), Some(e)) = (pom.find("<parent>"), pom.find("</parent>"))
        && e > s
    {
        format!("{}{}", &pom[..s], &pom[e + "</parent>".len()..])
    } else {
        pom.to_owned()
    };
    let start = stripped.find("<artifactId>")? + "<artifactId>".len();
    let end = stripped[start..].find("</artifactId>")? + start;
    let id = stripped[start..end].trim();
    if id.is_empty() { None } else { Some(id.to_owned()) }
}

fn extract_gradle_includes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("include") {
            let mut rest = t;
            while let Some(q1) = rest.find(['\'', '"']) {
                let quote = rest.as_bytes()[q1] as char;
                let after = &rest[q1 + 1..];
                if let Some(q2) = after.find(quote) {
                    out.push(after[..q2].to_owned());
                    rest = &after[q2 + 1..];
                } else {
                    break;
                }
            }
        }
    }
    out
}

fn discover_config_urls(root: &str, files: &[(String, String)]) -> Vec<(String, String)> {
    let mut result = Vec::new();
    for (abs_path, content) in files {
        let rel = make_rel_path(abs_path, root).replace('\\', "/");
        let file_name = rel.rsplit('/').next().unwrap_or("");
        let is_app_cfg = (file_name.starts_with("application") || file_name.starts_with("bootstrap"))
            && (file_name.ends_with(".yml")
                || file_name.ends_with(".yaml")
                || file_name.ends_with(".properties"));
        if !is_app_cfg || is_ignored_path(abs_path, root, true) {
            continue;
        }
        let prefix = rel
            .split("/src/")
            .next()
            .unwrap_or("")
            .trim_end_matches('/')
            .to_owned();
        let (port, ctx_path) = if file_name.ends_with(".properties") {
            parse_properties_server(content)
        } else {
            parse_yaml_server(content)
        };
        if port.is_some() || ctx_path.is_some() {
            let p = port.unwrap_or(8080);
            let cp = ctx_path
                .map(|c| {
                    let c = c.trim().trim_matches(['"', '\'']).to_owned();
                    if c == "/" { String::new() } else if c.starts_with('/') { c } else { format!("/{c}") }
                })
                .unwrap_or_default();
            result.push((prefix, format!("http://localhost:{p}{cp}")));
        }
    }
    result.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    result
}

fn find_best_url(dir_prefix: &str, configs: &[(String, String)]) -> Option<String> {
    for (cfg_prefix, url) in configs {
        if cfg_prefix == dir_prefix || (!cfg_prefix.is_empty() && dir_prefix.starts_with(cfg_prefix)) {
            return Some(url.clone());
        }
    }
    configs.iter().find(|(p, _)| p.is_empty()).map(|(_, u)| u.clone())
}

fn parse_properties_server(content: &str) -> (Option<u16>, Option<String>) {
    let mut port = None;
    let mut ctx = None;
    for line in content.lines() {
        let t = line.trim();
        if t.starts_with('#') || t.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if key == "server.port" {
                port = val.parse().ok();
            } else if key == "server.servlet.context-path" || key == "server.context-path" {
                ctx = Some(val.to_owned());
            }
        }
    }
    (port, ctx)
}

fn parse_yaml_server(content: &str) -> (Option<u16>, Option<String>) {
    let mut port = None;
    let mut ctx = None;
    let mut in_server = false;
    let mut server_indent = 0usize;
    let mut in_servlet = false;
    let mut servlet_indent = 0usize;

    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        if indent <= server_indent && trimmed != "server:" {
            if !trimmed.starts_with("server:") {
                in_server = false;
                in_servlet = false;
            }
        }
        if trimmed.starts_with("server:") {
            in_server = true;
            server_indent = indent;
            in_servlet = false;
            continue;
        }
        if in_server {
            if indent <= servlet_indent && !trimmed.starts_with("servlet:") {
                in_servlet = false;
            }
            if trimmed.starts_with("servlet:") {
                in_servlet = true;
                servlet_indent = indent;
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("port:")
                && !in_servlet
            {
                let val = rest.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']);
                if let Ok(p) = val.parse::<u16>() {
                    port = Some(p);
                }
            } else if let Some(rest) = trimmed.strip_prefix("context-path:")
                && (in_servlet || indent > server_indent)
            {
                let val = rest.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']);
                if !val.is_empty() {
                    ctx = Some(val.to_owned());
                }
            }
        }
    }
    (port, ctx)
}

fn extract_import_context(lines: &[&str]) -> ImportContext {
    let mut ctx = ImportContext::default();
    for raw in lines {
        let t = raw.trim();
        if t.is_empty() || t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
            continue;
        }
        if let Some(rest) = t.strip_prefix("package ") {
            let pkg = rest
                .split("//")
                .next()
                .unwrap_or("")
                .trim()
                .trim_end_matches(';')
                .trim();
            if !pkg.is_empty() {
                ctx.package = pkg.to_owned();
            }
            continue;
        }
        if let Some(rest) = t.strip_prefix("import ") {
            let imp = rest
                .split("//")
                .next()
                .unwrap_or("")
                .trim()
                .trim_end_matches(';')
                .trim();
            if imp.starts_with("static ") {
                continue;
            }
            if let Some(pkg) = imp.strip_suffix(".*") {
                if !pkg.is_empty() {
                    ctx.wildcards.push(pkg.to_owned());
                }
            } else if let Some((target, alias)) = imp.split_once(" as ") {
                let target = target.trim();
                let alias = alias.trim();
                if !target.is_empty() && !alias.is_empty() {
                    ctx.explicit.insert(alias.to_owned(), target.to_owned());
                }
            } else if let Some(simple) = imp.rsplit('.').next()
                && !simple.is_empty()
            {
                ctx.explicit.insert(simple.to_owned(), imp.to_owned());
            }
            continue;
        }
        if is_class_or_interface_decl(t) {
            break;
        }
    }
    ctx
}

fn qualify_name(pkg: &str, name: &str) -> String {
    if pkg.is_empty() {
        name.to_owned()
    } else {
        format!("{pkg}.{name}")
    }
}

fn collect_dtos(content: &str, out: &mut DtoIndex) {
    let lines: Vec<&str> = content.lines().collect();
    let imports = extract_import_context(&lines);
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some((name, super_name, is_record)) = parse_type_header(trimmed) {
            let fqn = qualify_name(&imports.package, &name);
            if is_record {
                // Java record Foo(String a, Long b)
                let mut sig = trimmed.to_owned();
                let mut j = i;
                while !sig.contains(')') && j + 1 < lines.len() {
                    j += 1;
                    sig.push(' ');
                    sig.push_str(lines[j].trim());
                }
                let mut fields = Vec::new();
                if let (Some(p1), Some(p2)) = (sig.find('('), sig.rfind(')'))
                    && p2 > p1
                {
                    for param in split_top_level(&sig[p1 + 1..p2], ',') {
                        if let Some((ty, nm)) = parse_param_type_and_name(&param) {
                            fields.push(DtoField {
                                name: nm,
                                type_name: ty,
                                comment: String::new(),
                            });
                        }
                    }
                }
                out.insert(fqn, DtoClass { imports: imports.clone(), super_name, fields });
                i = j + 1;
                continue;
            }

            // Collect body fields at brace depth 1 until matching '}'
            let mut fields = Vec::new();
            let mut depth = brace_delta(trimmed);
            let mut j = i + 1;
            let mut pending_comment = String::new();
            while j < lines.len() && depth > 0 {
                let lt = lines[j].trim();
                if depth == 1 {
                    if lt.starts_with("/**") || lt.starts_with('*') || lt.starts_with("//") {
                        let c = clean_comment_fragment(lt);
                        if !c.is_empty() && pending_comment.is_empty() {
                            pending_comment = c;
                        }
                    } else if let Some(api_prop) = extract_annotation_str(lt, &["ApiModelProperty", "Schema"]) {
                        if !api_prop.is_empty() {
                            pending_comment = api_prop;
                        }
                    } else if let Some((ty, nm)) = parse_java_or_kt_field(lt) {
                        fields.push(DtoField {
                            name: nm,
                            type_name: ty,
                            comment: std::mem::take(&mut pending_comment),
                        });
                    } else if !lt.starts_with('@') && !lt.is_empty() {
                        pending_comment.clear();
                    }
                }
                depth += brace_delta(lt);
                j += 1;
            }
            if !fields.is_empty() || super_name.is_some() {
                out.insert(fqn, DtoClass { imports: imports.clone(), super_name, fields });
            }
            i = j;
            continue;
        }
        i += 1;
    }
}

fn parse_type_header(line: &str) -> Option<(String, Option<String>, bool)> {
    if line.starts_with("//") || line.starts_with("/*") || line.starts_with('*') {
        return None;
    }
    let is_record = line.contains("record ");
    let kw = if is_record {
        "record "
    } else if line.contains("class ") {
        "class "
    } else {
        return None;
    };
    let pos = line.find(kw)?;
    let rest = line[pos + kw.len()..].trim();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if name.is_empty() {
        return None;
    }
    let super_name = if let Some(ext) = rest.find(" extends ") {
        let after = rest[ext + " extends ".len()..].trim();
        let sn: String = after
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect();
        if sn.is_empty() { None } else { Some(sn) }
    } else {
        None
    };
    Some((name, super_name, is_record))
}

fn parse_java_or_kt_field(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.starts_with('@')
        || t.contains('(')
        || t.contains("static ")
        || t.starts_with("package ")
        || t.starts_with("import ")
        || t.starts_with("return ")
        || t.starts_with('{')
        || t.starts_with('}')
    {
        return None;
    }
    // Kotlin val/var name: Type
    if let Some(rest) = t.strip_prefix("val ").or_else(|| t.strip_prefix("var ")) {
        let clean = rest.split('=').next()?.trim().trim_end_matches([',', ';']);
        let (nm, ty) = clean.split_once(':')?;
        return Some((ty.trim().trim_end_matches('?').to_owned(), nm.trim().to_owned()));
    }
    if !t.ends_with(';') {
        return None;
    }
    let no_semi = t.trim_end_matches(';').split('=').next()?.trim();
    parse_param_type_and_name(no_semi)
}

fn brace_delta(line: &str) -> i32 {
    let mut delta = 0i32;
    let mut in_str = false;
    let mut prev = '\0';
    for ch in line.chars() {
        if ch == '"' && prev != '\\' {
            in_str = !in_str;
        } else if !in_str {
            if ch == '{' {
                delta += 1;
            } else if ch == '}' {
                delta -= 1;
            }
        }
        prev = ch;
    }
    delta
}

#[derive(Clone, Debug, Default)]
struct AnnotationInfo {
    name: String,
    args: String,
}

pub fn parse_document_endpoints(path: &str, content: &str) -> Vec<ApiEndpoint> {
    if !is_source_file(path) {
        return Vec::new();
    }
    parse_source_endpoints(
        path,
        path,
        "",
        "http://localhost:8080",
        content,
        &DtoIndex::default(),
    )
}

fn parse_source_endpoints(
    abs_path: &str,
    rel_path: &str,
    module: &str,
    base_url: &str,
    content: &str,
    dto_index: &DtoIndex,
) -> Vec<ApiEndpoint> {
    let lines: Vec<&str> = content.lines().collect();
    let ctrl_imports = extract_import_context(&lines);
    let constants = extract_string_constants(&lines);

    let mut out = Vec::new();
    let mut pending_comments: Vec<String> = Vec::new();
    let mut pending_annotations: Vec<AnnotationInfo> = Vec::new();
    let mut in_block_comment = false;
    let mut block_comment_lines: Vec<String> = Vec::new();

    // Active class context (supports primary top-level controller class).
    let mut class_name = file_stem_name(rel_path);
    let mut class_summary = String::new();
    let mut class_prefixes: Vec<String> = vec![String::new()];
    let mut class_is_endpoint_container = false;
    let mut class_framework = "Spring MVC".to_owned();
    let mut brace_depth: i32 = 0;
    let mut class_depth: Option<i32> = None;

    let mut i = 0usize;
    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        // Handle block comments / Javadoc
        if in_block_comment {
            if let Some(end_idx) = trimmed.find("*/") {
                let part = clean_comment_fragment(&trimmed[..end_idx]);
                if !part.is_empty() {
                    block_comment_lines.push(part);
                }
                in_block_comment = false;
                if !block_comment_lines.is_empty() {
                    pending_comments.push(block_comment_lines[0].clone());
                    block_comment_lines.clear();
                }
            } else {
                let part = clean_comment_fragment(trimmed);
                if !part.is_empty() && block_comment_lines.is_empty() {
                    block_comment_lines.push(part);
                }
            }
            i += 1;
            continue;
        }

        if trimmed.starts_with("/*") {
            let after = trimmed.trim_start_matches("/*").trim_start_matches('*');
            if let Some(end_idx) = after.find("*/") {
                let part = clean_comment_fragment(&after[..end_idx]);
                if !part.is_empty() {
                    pending_comments.push(part);
                }
            } else {
                in_block_comment = true;
                block_comment_lines.clear();
                let part = clean_comment_fragment(after);
                if !part.is_empty() {
                    block_comment_lines.push(part);
                }
            }
            i += 1;
            continue;
        }

        if trimmed.starts_with("//") {
            let c = clean_comment_fragment(trimmed);
            if !c.is_empty() {
                pending_comments.push(c);
            }
            i += 1;
            continue;
        }

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Collect annotations (may span multiple lines if parentheses remain open)
        if trimmed.starts_with('@') {
            let (ann_list, next_i) = read_annotations_from(&lines, i);
            pending_annotations.extend(ann_list);
            i = next_i;
            continue;
        }

        // Detect top-level class / interface declaration (ignore inner classes)
        if class_depth.is_none() && is_class_or_interface_decl(trimmed) {
            if let Some(cname) = extract_declared_type_name(trimmed) {
                class_name = cname;
            }
            class_summary = resolve_summary(&pending_annotations, &pending_comments, true);
            let (prefixes, is_container, fw) = resolve_class_annotations(&pending_annotations, &constants);
            class_prefixes = prefixes;
            class_is_endpoint_container = is_container;
            class_framework = fw;
            class_depth = Some(brace_depth + brace_delta(trimmed));

            pending_annotations.clear();
            pending_comments.clear();
            brace_depth += brace_delta(trimmed);
            i += 1;
            continue;
        }

        // Inside class body (depth == class_depth): check for mapped endpoint methods
        if let Some(cd) = class_depth
            && brace_depth == cd
            && !pending_annotations.is_empty()
        {
            let mappings = resolve_method_annotations(&pending_annotations, &constants, &class_framework);
            if !mappings.is_empty() && (class_is_endpoint_container || has_mapping_annotation(&pending_annotations)) {
                let (sig_text, sig_end_i, method_line, method_col, method_name) =
                    read_method_signature(&lines, i);
                let summary = resolve_summary(&pending_annotations, &pending_comments, false);
                let (path_params, query_params, headers, body_json, content_type) =
                    extract_method_params(&sig_text, dto_index, &ctrl_imports);

                for (http_method, method_path, fw) in mappings {
                    for prefix in &class_prefixes {
                        let full_path = join_paths(prefix, &method_path);
                        let id = format!("{module}:{class_name}:{method_name}:{http_method}:{full_path}:{method_line}");
                        out.push(ApiEndpoint {
                            id,
                            module: module.to_owned(),
                            controller: class_name.clone(),
                            controller_summary: class_summary.clone(),
                            method_name: method_name.clone(),
                            http_method: http_method.clone(),
                            path: full_path,
                            summary: summary.clone(),
                            file_path: abs_path.to_owned(),
                            rel_path: rel_path.to_owned(),
                            line: method_line,
                            column: method_col,
                            framework: fw.clone(),
                            base_url: base_url.to_owned(),
                            path_params: path_params.clone(),
                            query_params: query_params.clone(),
                            headers: headers.clone(),
                            body_json: body_json.clone(),
                            content_type: content_type.clone(),
                        });
                    }
                }

                pending_annotations.clear();
                pending_comments.clear();
                for l in &lines[i..=sig_end_i] {
                    brace_depth += brace_delta(l);
                }
                i = sig_end_i + 1;
                continue;
            }
        }

        // Non-endpoint statement: reset pending annotations/comments when encountering code lines
        if !trimmed.starts_with("package ") && !trimmed.starts_with("import ") {
            pending_annotations.clear();
            pending_comments.clear();
        }
        brace_depth += brace_delta(trimmed);
        if let Some(cd) = class_depth
            && brace_depth < cd
        {
            class_depth = None;
        }
        i += 1;
    }

    out
}

fn file_stem_name(path: &str) -> String {
    let fname = path.rsplit(['/', '\\']).next().unwrap_or(path);
    fname
        .strip_suffix(".java")
        .or_else(|| fname.strip_suffix(".kt"))
        .unwrap_or(fname)
        .to_owned()
}

fn extract_string_constants(lines: &[&str]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for raw in lines {
        let t = raw.trim();
        if (t.contains("static final String ") || t.contains("const val "))
            && let Some((lhs, rhs)) = t.split_once('=')
            && let Some(name) = lhs.split_whitespace().last()
            && let Some(val) = extract_quoted_literal(rhs.trim().trim_end_matches(';'))
        {
            map.insert(name.to_owned(), val);
        }
    }
    map
}

fn extract_quoted_literal(s: &str) -> Option<String> {
    let s = s.trim();
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        Some(s[1..s.len() - 1].to_owned())
    } else {
        None
    }
}

fn clean_comment_fragment(s: &str) -> String {
    let t = s
        .trim()
        .trim_start_matches("/**")
        .trim_start_matches("/*")
        .trim_start_matches("*/")
        .trim_start_matches("//")
        .trim_start_matches('*')
        .trim();
    if t.is_empty() || t.starts_with('@') || t.chars().all(|c| c == '-' || c == '=' || c == '*') {
        return String::new();
    }
    // Skip author/date tags like "zhaozhx 26/11/18" or HTML-only tags
    if t.starts_with('<') && t.ends_with('>') {
        return String::new();
    }
    t.to_owned()
}

fn read_annotations_from(lines: &[&str], start: usize) -> (Vec<AnnotationInfo>, usize) {
    let mut buf = String::new();
    let mut i = start;
    let mut paren_depth = 0i32;
    let mut brace_depth = 0i32;

    while i < lines.len() {
        let t = lines[i].trim();
        if i > start && paren_depth == 0 && brace_depth == 0 && !t.starts_with('@') {
            break;
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(t);
        for ch in t.chars() {
            match ch {
                '(' => paren_depth += 1,
                ')' => paren_depth = (paren_depth - 1).max(0),
                '{' => brace_depth += 1,
                '}' => brace_depth = (brace_depth - 1).max(0),
                _ => {}
            }
        }
        i += 1;
        if paren_depth == 0 && brace_depth == 0 {
            if i < lines.len() && lines[i].trim().starts_with('@') {
                continue;
            }
            break;
        }
    }

    let mut result = Vec::new();
    let bytes = buf.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] == b'@' {
            pos += 1;
            let name_start = pos;
            while pos < bytes.len()
                && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_' || bytes[pos] == b'.')
            {
                pos += 1;
            }
            let full_name = &buf[name_start..pos];
            let short_name = full_name.rsplit('.').next().unwrap_or(full_name).to_owned();
            while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
                pos += 1;
            }
            let mut args = String::new();
            if pos < bytes.len() && bytes[pos] == b'(' {
                let args_start = pos + 1;
                let mut d = 0i32;
                let mut in_str = false;
                let mut escaped = false;
                while pos < bytes.len() {
                    let b = bytes[pos];
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' && in_str {
                        escaped = true;
                    } else if b == b'"' {
                        in_str = !in_str;
                    } else if !in_str {
                        if b == b'(' {
                            d += 1;
                        } else if b == b')' {
                            d -= 1;
                            if d == 0 {
                                args = buf[args_start..pos].trim().to_owned();
                                pos += 1;
                                break;
                            }
                        }
                    }
                    pos += 1;
                }
            }
            if !short_name.is_empty() {
                result.push(AnnotationInfo { name: short_name, args });
            }
        } else {
            pos += 1;
        }
    }

    (result, i)
}

fn is_class_or_interface_decl(line: &str) -> bool {
    let t = line.trim();
    if t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
        return false;
    }
    let has_kw = t.contains(" class ")
        || t.starts_with("class ")
        || t.contains(" interface ")
        || t.starts_with("interface ")
        || t.contains(" object ")
        || t.starts_with("object ");
    has_kw && !t.ends_with(';')
}

fn extract_declared_type_name(line: &str) -> Option<String> {
    for kw in ["class ", "interface ", "object "] {
        if let Some(pos) = line.find(kw) {
            let rest = line[pos + kw.len()..].trim();
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

fn resolve_summary(anns: &[AnnotationInfo], comments: &[String], is_class: bool) -> String {
    for ann in anns {
        if ann.name == "Operation"
            && let Some(s) = extract_named_or_default_string(&ann.args, &["summary", "description"])
        {
            return s;
        }
        if ann.name == "ApiOperation"
            && let Some(s) = extract_named_or_default_string(&ann.args, &["value", "notes"])
        {
            return s;
        }
        if is_class && (ann.name == "Tag" || ann.name == "Api") {
            let keys: &[&str] = if ann.name == "Tag" {
                &["name", "description"]
            } else {
                &["tags", "value", "description"]
            };
            if let Some(s) = extract_named_or_default_string(&ann.args, keys) {
                return s;
            }
        }
    }
    comments.last().cloned().unwrap_or_default()
}

fn resolve_class_annotations(
    anns: &[AnnotationInfo],
    constants: &HashMap<String, String>,
) -> (Vec<String>, bool, String) {
    let mut prefixes = Vec::new();
    let mut is_container = false;
    let mut fw = "Spring MVC".to_owned();

    for ann in anns {
        match ann.name.as_str() {
            "RestController" | "Controller" | "RestControllerAdvice" => {
                is_container = true;
            }
            "FeignClient" => {
                is_container = true;
                fw = "OpenFeign".to_owned();
                let paths = extract_paths_from_args(&ann.args, &["path"], constants);
                prefixes.extend(paths);
            }
            "RequestMapping" => {
                let paths = extract_paths_from_args(&ann.args, &["value", "path"], constants);
                prefixes.extend(paths);
            }
            "Path" => {
                is_container = true;
                fw = "JAX-RS".to_owned();
                let paths = extract_paths_from_args(&ann.args, &["value"], constants);
                prefixes.extend(paths);
            }
            _ => {}
        }
    }

    if prefixes.is_empty() {
        prefixes.push(String::new());
    }
    (prefixes, is_container, fw)
}

fn has_mapping_annotation(anns: &[AnnotationInfo]) -> bool {
    anns.iter().any(|a| {
        matches!(
            a.name.as_str(),
            "RequestMapping"
                | "GetMapping"
                | "PostMapping"
                | "PutMapping"
                | "DeleteMapping"
                | "PatchMapping"
                | "GET"
                | "POST"
                | "PUT"
                | "DELETE"
                | "PATCH"
                | "HEAD"
                | "OPTIONS"
        )
    })
}

fn resolve_method_annotations(
    anns: &[AnnotationInfo],
    constants: &HashMap<String, String>,
    class_fw: &str,
) -> Vec<(String, String, String)> {
    let mut results = Vec::new();
    let mut jaxrs_methods = Vec::new();
    let mut jaxrs_paths = Vec::new();

    for ann in anns {
        match ann.name.as_str() {
            "GetMapping" => {
                for p in extract_paths_or_empty(&ann.args, constants) {
                    results.push(("GET".into(), p, class_fw.to_owned()));
                }
            }
            "PostMapping" => {
                for p in extract_paths_or_empty(&ann.args, constants) {
                    results.push(("POST".into(), p, class_fw.to_owned()));
                }
            }
            "PutMapping" => {
                for p in extract_paths_or_empty(&ann.args, constants) {
                    results.push(("PUT".into(), p, class_fw.to_owned()));
                }
            }
            "DeleteMapping" => {
                for p in extract_paths_or_empty(&ann.args, constants) {
                    results.push(("DELETE".into(), p, class_fw.to_owned()));
                }
            }
            "PatchMapping" => {
                for p in extract_paths_or_empty(&ann.args, constants) {
                    results.push(("PATCH".into(), p, class_fw.to_owned()));
                }
            }
            "RequestMapping" => {
                let methods = extract_request_methods(&ann.args);
                let paths = extract_paths_or_empty(&ann.args, constants);
                for m in methods {
                    for p in &paths {
                        results.push((m.clone(), p.clone(), class_fw.to_owned()));
                    }
                }
            }
            "GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "HEAD" | "OPTIONS" => {
                jaxrs_methods.push(ann.name.clone());
            }
            "Path" => {
                jaxrs_paths.extend(extract_paths_or_empty(&ann.args, constants));
            }
            _ => {}
        }
    }

    if !jaxrs_methods.is_empty() {
        if jaxrs_paths.is_empty() {
            jaxrs_paths.push(String::new());
        }
        for m in jaxrs_methods {
            for p in &jaxrs_paths {
                results.push((m.clone(), p.clone(), "JAX-RS".into()));
            }
        }
    }

    results
}

fn extract_paths_or_empty(args: &str, constants: &HashMap<String, String>) -> Vec<String> {
    let paths = extract_paths_from_args(args, &["value", "path"], constants);
    if paths.is_empty() { vec![String::new()] } else { paths }
}

fn extract_paths_from_args(
    args: &str,
    keys: &[&str],
    constants: &HashMap<String, String>,
) -> Vec<String> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return vec![];
    }
    // Check named keys first (`value = ...`, `path = ...`)
    for part in split_top_level(trimmed, ',') {
        let p = part.trim();
        if let Some((k, v)) = p.split_once('=') {
            if keys.contains(&k.trim()) {
                return parse_string_or_array_expr(v.trim(), constants);
            }
        } else if !p.contains('=') {
            // Positional argument e.g. @GetMapping("/users") or @GetMapping({"/a", "/b"})
            return parse_string_or_array_expr(p, constants);
        }
    }
    vec![]
}

fn parse_string_or_array_expr(expr: &str, constants: &HashMap<String, String>) -> Vec<String> {
    let t = expr.trim();
    if t.starts_with('{') && t.ends_with('}') {
        let inner = &t[1..t.len() - 1];
        return split_top_level(inner, ',')
            .into_iter()
            .filter_map(|item| eval_string_expr(item.trim(), constants))
            .collect();
    }
    if let Some(s) = eval_string_expr(t, constants) {
        return vec![s];
    }
    vec![]
}

fn eval_string_expr(expr: &str, constants: &HashMap<String, String>) -> Option<String> {
    let mut out = String::new();
    let mut matched = false;
    for part in split_top_level(expr, '+') {
        let p = part.trim();
        if let Some(lit) = extract_quoted_literal(p) {
            out.push_str(&lit);
            matched = true;
        } else if let Some(val) = constants.get(p) {
            out.push_str(val);
            matched = true;
        } else if !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            // Unresolved constant reference
            out.push_str(&format!("${{{p}}}"));
            matched = true;
        }
    }
    if matched { Some(out) } else { None }
}

fn extract_request_methods(args: &str) -> Vec<String> {
    let mut methods = Vec::new();
    for m in ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"] {
        let pat = format!("RequestMethod.{m}");
        if args.contains(&pat) {
            methods.push(m.to_owned());
        }
    }
    if methods.is_empty() {
        methods.push("GET".to_owned());
    }
    methods
}

fn extract_named_or_default_string(args: &str, keys: &[&str]) -> Option<String> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return None;
    }
    for part in split_top_level(trimmed, ',') {
        let p = part.trim();
        if let Some((k, v)) = p.split_once('=') {
            if keys.contains(&k.trim()) {
                let v = v.trim();
                if let Some(lit) = extract_quoted_literal(v) {
                    return Some(lit);
                }
                if v.starts_with('{') && v.ends_with('}') {
                    let items = parse_string_or_array_expr(v, &HashMap::new());
                    if !items.is_empty() {
                        return Some(items.join(", "));
                    }
                }
            }
        } else if let Some(lit) = extract_quoted_literal(p) {
            return Some(lit);
        }
    }
    None
}

fn read_method_signature(lines: &[&str], start: usize) -> (String, usize, u32, u32, String) {
    let mut sig = String::new();
    let mut i = start;
    let mut paren_depth = 0i32;
    let mut seen_paren = false;
    let mut method_line = start as u32;
    let mut method_col = 0u32;

    while i < lines.len() {
        let raw = lines[i];
        let t = raw.trim();
        if !seen_paren && raw.contains('(') {
            method_line = i as u32;
            if let Some(name) = extract_method_name_before_paren(raw)
                && let Some(byte_pos) = raw.find(&name)
            {
                method_col = raw[..byte_pos].encode_utf16().count() as u32;
            }
        }
        if !sig.is_empty() {
            sig.push(' ');
        }
        sig.push_str(t);

        for ch in t.chars() {
            if ch == '(' {
                seen_paren = true;
                paren_depth += 1;
            } else if ch == ')' && seen_paren {
                paren_depth = (paren_depth - 1).max(0);
            }
        }
        if seen_paren && paren_depth == 0 && (t.contains('{') || t.ends_with(';')) {
            break;
        }
        if i - start >= 20 {
            break;
        }
        i += 1;
    }

    let method_name = extract_method_name_before_paren(&sig).unwrap_or_else(|| "endpoint".into());
    (sig, i.min(lines.len().saturating_sub(1)), method_line, method_col, method_name)
}

fn extract_method_name_before_paren(sig: &str) -> Option<String> {
    let paren = sig.find('(')?;
    let before = sig[..paren].trim();
    let token = before.split_whitespace().last()?;
    let clean: String = token
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if clean.is_empty() { None } else { Some(clean) }
}

fn extract_method_params(
    sig: &str,
    dto_index: &DtoIndex,
    ctrl_imports: &ImportContext,
) -> (Vec<KeyValueItem>, Vec<KeyValueItem>, Vec<KeyValueItem>, Option<String>, Option<String>) {
    let mut path_params = Vec::new();
    let mut query_params = Vec::new();
    let mut headers = Vec::new();
    let mut body_json = None;
    let mut content_type = None;

    let Some(p1) = sig.find('(') else {
        return (path_params, query_params, headers, body_json, content_type);
    };
    // Find matching closing paren for parameter list
    let mut depth = 0i32;
    let mut p2 = None;
    for (idx, ch) in sig[p1..].char_indices() {
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if depth == 0 {
                p2 = Some(p1 + idx);
                break;
            }
        }
    }
    let Some(p2) = p2 else {
        return (path_params, query_params, headers, body_json, content_type);
    };

    for raw_param in split_top_level(&sig[p1 + 1..p2], ',') {
        let param = raw_param.trim();
        if param.is_empty() {
            continue;
        }
        let clean_decl = strip_param_annotations(param);
        let Some((ty, nm)) = parse_param_type_and_name(&clean_decl) else {
            continue;
        };

        // Skip framework-injected non-input parameters
        if matches!(
            ty.as_str(),
            "HttpServletRequest"
                | "HttpServletResponse"
                | "HttpSession"
                | "Principal"
                | "Authentication"
                | "BindingResult"
                | "Errors"
                | "Model"
                | "ModelMap"
        ) || param.contains("@RequestAttribute")
            || param.contains("@AuthenticationPrincipal")
        {
            continue;
        }

        if param.contains("@RequestBody") {
            let sample = build_sample_json(&ty, dto_index, ctrl_imports, 0);
            body_json = Some(serde_json::to_string_pretty(&sample).unwrap_or_else(|_| "{}".into()));
            content_type = Some("application/json".into());
        } else if param.contains("@PathVariable") {
            let key = extract_annotation_str(param, &["PathVariable"]).unwrap_or_else(|| nm.clone());
            path_params.push(KeyValueItem {
                key,
                value: sample_scalar_str(&ty),
                description: ty,
                enabled: true,
            });
        } else if param.contains("@RequestHeader") {
            let key = extract_annotation_str(param, &["RequestHeader"]).unwrap_or_else(|| nm.clone());
            headers.push(KeyValueItem {
                key,
                value: sample_scalar_str(&ty),
                description: ty,
                enabled: true,
            });
        } else if param.contains("@RequestParam") || is_simple_scalar_or_query_dto(&ty) {
            if is_simple_scalar(&ty) {
                let key = extract_annotation_str(param, &["RequestParam"]).unwrap_or_else(|| nm.clone());
                let default_val = extract_named_attr_in_param(param, "defaultValue")
                    .unwrap_or_else(|| sample_scalar_str(&ty));
                query_params.push(KeyValueItem {
                    key,
                    value: default_val,
                    description: ty,
                    enabled: true,
                });
            } else if let Some(dto) = dto_index.resolve(&ty, ctrl_imports) {
                for (f, _) in collect_all_fields(dto, dto_index, 0) {
                    query_params.push(KeyValueItem {
                        key: f.name.clone(),
                        value: sample_scalar_str(&f.type_name),
                        description: if f.comment.is_empty() { f.type_name.clone() } else { f.comment.clone() },
                        enabled: false,
                    });
                }
            }
        }
    }

    (path_params, query_params, headers, body_json, content_type)
}

fn strip_param_annotations(param: &str) -> String {
    let bytes = param.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            i += 1;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'(' {
                let mut d = 0i32;
                let mut in_str = false;
                let mut esc = false;
                while i < bytes.len() {
                    let b = bytes[i];
                    if esc {
                        esc = false;
                    } else if b == b'\\' && in_str {
                        esc = true;
                    } else if b == b'"' {
                        in_str = !in_str;
                    } else if !in_str {
                        if b == b'(' {
                            d += 1;
                        } else if b == b')' {
                            d -= 1;
                            if d == 0 {
                                i += 1;
                                break;
                            }
                        }
                    }
                    i += 1;
                }
            }
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    out.trim().to_owned()
}

fn parse_param_type_and_name(decl: &str) -> Option<(String, String)> {
    let t = decl.trim().trim_start_matches("final ").trim_start_matches("private ").trim_start_matches("protected ").trim_start_matches("public ");
    // Handle Kotlin `name: Type`
    if let Some((nm, ty)) = t.split_once(':') {
        let nm_clean = nm.split_whitespace().last()?.trim();
        let ty_clean = ty.split('=').next()?.trim().trim_end_matches('?');
        if !nm_clean.is_empty() && !ty_clean.is_empty() {
            return Some((ty_clean.to_owned(), nm_clean.to_owned()));
        }
    }
    // Java `Type name` (type might have generics `List<Long> ids`)
    let last_space = t.rfind(|c: char| c.is_whitespace())?;
    let ty = t[..last_space].trim();
    let nm = t[last_space..].trim();
    if ty.is_empty() || nm.is_empty() {
        None
    } else {
        Some((ty.to_owned(), nm.to_owned()))
    }
}

fn extract_annotation_str(text: &str, names: &[&str]) -> Option<String> {
    for name in names {
        let needle = format!("@{name}(");
        if let Some(pos) = text.find(&needle) {
            let after = &text[pos + needle.len()..];
            if let Some(end) = after.find(')') {
                let args = &after[..end];
                if let Some(s) = extract_named_or_default_string(args, &["value", "name"])
                    && !s.is_empty()
                {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn extract_named_attr_in_param(param: &str, key: &str) -> Option<String> {
    let needle = format!("{key}");
    let pos = param.find(&needle)?;
    let rest = param[pos + needle.len()..].trim_start();
    let after_eq = rest.strip_prefix('=')?.trim_start();
    if after_eq.starts_with('"') {
        let end = after_eq[1..].find('"')?;
        Some(after_eq[1..1 + end].to_owned())
    } else {
        None
    }
}

fn simple_type_name(ty: &str) -> &str {
    ty.split('<')
        .next()
        .unwrap_or(ty)
        .rsplit('.')
        .next()
        .unwrap_or(ty)
        .trim()
}

fn is_simple_scalar(ty: &str) -> bool {
    matches!(
        simple_type_name(ty),
        "String"
            | "int"
            | "Integer"
            | "long"
            | "Long"
            | "double"
            | "Double"
            | "float"
            | "Float"
            | "boolean"
            | "Boolean"
            | "BigDecimal"
            | "LocalDate"
            | "LocalDateTime"
            | "Date"
            | "Int"
    )
}

fn is_simple_scalar_or_query_dto(ty: &str) -> bool {
    is_simple_scalar(ty)
        || ty.contains("Query")
        || ty.contains("Param")
        || ty.contains("DTO")
        || ty.contains("Dto")
        || ty.contains("Page")
}

fn sample_scalar_str(ty: &str) -> String {
    match simple_type_name(ty) {
        "int" | "Integer" | "long" | "Long" | "Int" | "short" | "Short" => "1".into(),
        "double" | "Double" | "float" | "Float" | "BigDecimal" => "0.0".into(),
        "boolean" | "Boolean" => "true".into(),
        "LocalDate" => "2026-01-01".into(),
        "LocalDateTime" | "Date" => "2026-01-01 00:00:00".into(),
        _ => "".into(),
    }
}

fn collect_all_fields<'a>(
    dto: &'a DtoClass,
    dto_index: &'a DtoIndex,
    depth: usize,
) -> Vec<(&'a DtoField, &'a ImportContext)> {
    let mut fields = Vec::new();
    if depth < 3
        && let Some(sup) = &dto.super_name
        && let Some(parent) = dto_index.resolve(sup, &dto.imports)
    {
        fields.extend(collect_all_fields(parent, dto_index, depth + 1));
    }
    for f in &dto.fields {
        fields.push((f, &dto.imports));
    }
    fields
}

fn build_sample_json(
    ty: &str,
    dto_index: &DtoIndex,
    ctx: &ImportContext,
    depth: usize,
) -> serde_json::Value {
    let trimmed = ty.trim();
    if let Some(inner) = extract_generic_arg(trimmed, &["List", "Set", "Collection", "ArrayList"]) {
        return serde_json::Value::Array(vec![build_sample_json(inner, dto_index, ctx, depth + 1)]);
    }
    let base = simple_type_name(trimmed);
    match base {
        "String" | "CharSequence" => serde_json::Value::String("".into()),
        "int" | "Integer" | "long" | "Long" | "Int" | "short" | "Short" => serde_json::json!(0),
        "double" | "Double" | "float" | "Float" | "BigDecimal" => serde_json::json!(0.0),
        "boolean" | "Boolean" => serde_json::json!(false),
        "LocalDate" => serde_json::json!("2026-01-01"),
        "LocalDateTime" | "Date" => serde_json::json!("2026-01-01T00:00:00"),
        "Map" | "HashMap" | "LinkedHashMap" => serde_json::json!({}),
        _ => {
            if depth >= 3 {
                return serde_json::json!({});
            }
            if let Some(dto) = dto_index.resolve(trimmed, ctx) {
                let mut map = serde_json::Map::new();
                for (f, decl_imports) in collect_all_fields(dto, dto_index, 0) {
                    if f.name == "serialVersionUID" {
                        continue;
                    }
                    map.insert(f.name.clone(), build_sample_json(&f.type_name, dto_index, decl_imports, depth + 1));
                }
                serde_json::Value::Object(map)
            } else {
                serde_json::json!({})
            }
        }
    }
}

fn extract_generic_arg<'a>(ty: &'a str, wrappers: &[&str]) -> Option<&'a str> {
    let base = simple_type_name(ty);
    if !wrappers.contains(&base) {
        return None;
    }
    let lt = ty.find('<')?;
    let gt = ty.rfind('>')?;
    if gt > lt + 1 {
        Some(ty[lt + 1..gt].trim())
    } else {
        None
    }
}

pub fn join_paths(prefix: &str, suffix: &str) -> String {
    let p = prefix.trim().trim_matches('/');
    let s = suffix.trim().trim_matches('/');
    match (p.is_empty(), s.is_empty()) {
        (true, true) => "/".to_owned(),
        (true, false) => format!("/{s}"),
        (false, true) => format!("/{p}"),
        (false, false) => format!("/{p}/{s}"),
    }
}

fn split_top_level(text: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut paren = 0i32;
    let mut brace = 0i32;
    let mut angle = 0i32;
    let mut in_str = false;
    let mut escaped = false;

    for ch in text.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_str {
            current.push(ch);
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
            current.push(ch);
            continue;
        }
        if !in_str {
            match ch {
                '(' => paren += 1,
                ')' => paren = (paren - 1).max(0),
                '{' => brace += 1,
                '}' => brace = (brace - 1).max(0),
                '<' => angle += 1,
                '>' => angle = (angle - 1).max(0),
                c if c == sep && paren == 0 && brace == 0 && angle == 0 => {
                    parts.push(std::mem::take(&mut current));
                    continue;
                }
                _ => {}
            }
        }
        current.push(ch);
    }
    if !current.trim().is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_spring_controller_and_modules_and_dto() {
        let root_pom = "<project><artifactId>xiaowan</artifactId></project>";
        let mod_pom = "<project><parent><artifactId>xiaowan</artifactId></parent><artifactId>ruoyi-modules-openapi</artifactId></project>";
        let app_yml = "server:\n  port: 9201\n  servlet:\n    context-path: /openapi\n";
        let dto_src = r#"
package com.ruoyi.openapi;
public class TokenReq {
    /** 目标系统编码 */
    private String systemCode;
    private Long userId;
}
"#;
        let ctrl_src = r#"
package com.ruoyi.openapi.controller;
import com.ruoyi.openapi.TokenReq;
import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping("/external/heatstation/users")
public class TargetTokenController {
    /**
     * 接收取 Token 请求，转给目标系统
     */
    @PostMapping("/getTargetSystemToken")
    public ApiResponse<String> getTargetSystemToken(@RequestBody TokenReq req, @RequestParam("source") String source) {
        return null;
    }
}
"#;
        let files = vec![
            ("/proj/pom.xml".into(), root_pom.into()),
            ("/proj/ruoyi-modules/ruoyi-modules-openapi/pom.xml".into(), mod_pom.into()),
            ("/proj/ruoyi-modules/ruoyi-modules-openapi/src/main/resources/application.yml".into(), app_yml.into()),
            ("/proj/ruoyi-modules/ruoyi-modules-openapi/src/main/java/com/ruoyi/openapi/TokenReq.java".into(), dto_src.into()),
            ("/proj/ruoyi-modules/ruoyi-modules-openapi/src/main/java/com/ruoyi/openapi/TargetTokenController.java".into(), ctrl_src.into()),
        ];

        let res = scan_files("/proj", "xiaowan", "http://localhost:8080", true, &files);
        assert_eq!(res.endpoints.len(), 1);
        let ep = &res.endpoints[0];
        assert_eq!(ep.module, "ruoyi-modules-openapi");
        assert_eq!(ep.http_method, "POST");
        assert_eq!(ep.path, "/external/heatstation/users/getTargetSystemToken");
        assert_eq!(ep.summary, "接收取 Token 请求，转给目标系统");
        assert_eq!(ep.base_url, "http://localhost:9201/openapi");
        assert_eq!(ep.query_params.len(), 1);
        assert_eq!(ep.query_params[0].key, "source");
        let body = ep.body_json.as_ref().unwrap();
        assert!(body.contains("systemCode"));
        assert!(body.contains("userId"));
    }

    #[test]
    fn handles_one_line_methods_and_multiline_signatures() {
        let src = r#"
package com.suicheji.controller;
@RestController
@RequestMapping("/api")
public class VehicleController {
  @GetMapping("/vehicle-models")
  public ApiResponse<String> models(VehicleModelQuery query) { return ApiResponse.ok(); }
  @GetMapping("/vehicles/{id}")
  public ApiResponse<String> detail(@RequestAttribute(Auth.USER) User user, @PathVariable @Positive Long id) {
    return ApiResponse.ok();
  }
  @PutMapping("/vehicles/{id}")
  public ApiResponse<String> update(@RequestAttribute(Auth.USER) User user, @PathVariable @Positive Long id,
      @Valid @RequestBody VehicleUpdateRequest request) { return ApiResponse.ok(); }
}
"#;
        let files = vec![
            ("/s/pom.xml".into(), "<project><artifactId>suicheji-api</artifactId></project>".into()),
            ("/s/src/main/java/com/suicheji/controller/VehicleController.java".into(), src.into()),
        ];
        let res = scan_files("/s", "suicheji", "http://localhost:8080", true, &files);
        assert_eq!(res.endpoints.len(), 3);
        assert_eq!(res.endpoints[0].path, "/api/vehicle-models");
        assert_eq!(res.endpoints[1].path, "/api/vehicles/{id}");
        assert_eq!(res.endpoints[1].path_params.len(), 1);
        assert_eq!(res.endpoints[1].path_params[0].key, "id");
        assert_eq!(res.endpoints[2].http_method, "PUT");
        assert!(res.endpoints[2].body_json.is_some());
    }

    #[test]
    fn extracts_tag_operation_and_javadoc_controller_summary() {
        let src = r#"
package com.ruoyi.csm.controller;

/**
 * 交款方式控制器
 *
 * @author author
 */
@Tag(name = "交款方式管理接口")
@Slf4j
@RestController
@RequestMapping("/paymentMethod")
@RequiredArgsConstructor
public class PaymentMethodController extends BaseController {

    private final IPaymentMethodService paymentMethodService;

    @Operation(summary = "列表查询")
    @GetMapping("/list")
    public R<List<PaymentMethod>> getPaymentMethodList() {
        return R.ok(paymentMethodService.getPaymentMethodList());
    }

    @Operation(summary = "新增")
    @PostMapping
    public R<Void> add() { return R.ok(); }
}
"#;
        let files = vec![
            ("/w/ruoyi-modules/ruoyi-modules-csm/pom.xml".into(), "<project><artifactId>ruoyi-modules-csm</artifactId></project>".into()),
            ("/w/ruoyi-modules/ruoyi-modules-csm/src/main/java/com/ruoyi/csm/controller/PaymentMethodController.java".into(), src.into()),
        ];
        let res = scan_files("/w", "xiaowan", "http://localhost:8080", true, &files);
        assert_eq!(res.endpoints.len(), 2);
        assert_eq!(res.endpoints[0].controller, "PaymentMethodController");
        assert_eq!(res.endpoints[0].controller_summary, "交款方式管理接口");
        assert_eq!(res.endpoints[0].summary, "列表查询");
        assert_eq!(res.endpoints[0].path, "/paymentMethod/list");
        assert_eq!(res.endpoints[1].http_method, "POST");
        assert_eq!(res.endpoints[1].summary, "新增");
        assert_eq!(res.endpoints[1].path, "/paymentMethod");
    }

    #[test]
    fn resolves_dtos_by_package_and_import_context() {
        let dto_a = r#"
package a;
import a.sub.NestedItem;
public class RequestDto {
    private String account;
    private NestedItem item;
}
"#;
        let nested_a = r#"
package a.sub;
public class NestedItem {
    private String code;
}
"#;
        let dto_z = r#"
package z;
import z.sub.NestedItem;
public class RequestDto {
    private Long invoiceId;
    private NestedItem item;
}
"#;
        let nested_z = r#"
package z.sub;
public class NestedItem {
    private Long wrongNumber;
}
"#;
        let ctrl_account = r#"
package c;
import a.RequestDto;
import org.springframework.web.bind.annotation.*;
@RestController
public class AccountController {
    @PostMapping("/account")
    public void save(@RequestBody RequestDto dto) {}
}
"#;
        let ctrl_ambiguous = r#"
package c;
import ext.RequestDto;
import org.springframework.web.bind.annotation.*;
@RestController
public class ExternalController {
    @PostMapping("/external")
    public void ext(@RequestBody RequestDto dto) {}
}
"#;
        let files = vec![
            ("/p/src/main/java/a/RequestDto.java".into(), dto_a.into()),
            ("/p/src/main/java/a/sub/NestedItem.java".into(), nested_a.into()),
            ("/p/src/main/java/z/RequestDto.java".into(), dto_z.into()),
            ("/p/src/main/java/z/sub/NestedItem.java".into(), nested_z.into()),
            ("/p/src/main/java/c/AccountController.java".into(), ctrl_account.into()),
            ("/p/src/main/java/c/ExternalController.java".into(), ctrl_ambiguous.into()),
        ];

        let res = scan_files("/p", "demo", "http://localhost:8080", true, &files);
        let acct = res.endpoints.iter().find(|e| e.path == "/account").unwrap();
        let acct_json: serde_json::Value = serde_json::from_str(acct.body_json.as_ref().unwrap()).unwrap();
        assert!(acct_json.get("account").is_some(), "expected a.RequestDto.account, got {acct_json}");
        assert!(acct_json.get("invoiceId").is_none(), "must not borrow z.RequestDto.invoiceId, got {acct_json}");
        assert!(acct_json["item"].get("code").is_some(), "expected a.sub.NestedItem.code, got {acct_json}");
        assert!(acct_json["item"].get("wrongNumber").is_none(), "must not borrow z.sub.NestedItem, got {acct_json}");

        let ext = res.endpoints.iter().find(|e| e.path == "/external").unwrap();
        let ext_json: serde_json::Value = serde_json::from_str(ext.body_json.as_ref().unwrap()).unwrap();
        assert_eq!(ext_json, serde_json::json!({}), "external/unmatched import must stay empty");
    }

    #[test]
    fn preserves_declaring_imports_for_inherited_dto_fields() {
        let item_a = r#"
package a.items;
public class Item {
    private String expected;
}
"#;
        let base_a = r#"
package a;
import a.items.Item;
public class Base {
    private Item detail;
}
"#;
        let item_b = r#"
package b.items;
public class Item {
    private Long wrong;
}
"#;
        let req_b = r#"
package b;
import a.Base;
import b.items.Item;
public class Request extends Base {
    private String name;
    private Item childItem;
}
"#;
        let req_b_no_item = r#"
package b;
import a.Base;
public class RequestNoChildItem extends Base {
    private String name;
}
"#;
        let ctrl = r#"
package c;
import b.Request;
import b.RequestNoChildItem;
import org.springframework.web.bind.annotation.*;
@RestController
public class InheritController {
    @PostMapping("/inherit")
    public void submit(@RequestBody Request req) {}

    @PostMapping("/inherit-clean")
    public void submitClean(@RequestBody RequestNoChildItem req) {}
}
"#;
        let files = vec![
            ("/p/src/main/java/a/items/Item.java".into(), item_a.into()),
            ("/p/src/main/java/a/Base.java".into(), base_a.into()),
            ("/p/src/main/java/b/items/Item.java".into(), item_b.into()),
            ("/p/src/main/java/b/Request.java".into(), req_b.into()),
            ("/p/src/main/java/b/RequestNoChildItem.java".into(), req_b_no_item.into()),
            ("/p/src/main/java/c/InheritController.java".into(), ctrl.into()),
        ];

        let res = scan_files("/p", "demo", "http://localhost:8080", true, &files);

        let ep = res.endpoints.iter().find(|e| e.path == "/inherit").unwrap();
        let body: serde_json::Value = serde_json::from_str(ep.body_json.as_ref().unwrap()).unwrap();
        assert!(body["detail"].get("expected").is_some(), "inherited field must use a.items.Item, got {body}");
        assert!(body["detail"].get("wrong").is_none(), "inherited field must not use child import b.items.Item, got {body}");
        assert!(body["childItem"].get("wrong").is_some(), "child field must still use b.items.Item, got {body}");
        assert!(body.get("name").is_some());

        let ep_clean = res.endpoints.iter().find(|e| e.path == "/inherit-clean").unwrap();
        let body_clean: serde_json::Value = serde_json::from_str(ep_clean.body_json.as_ref().unwrap()).unwrap();
        assert!(body_clean["detail"].get("expected").is_some(), "inherited field must resolve even when child has no Item import, got {body_clean}");
    }
}
