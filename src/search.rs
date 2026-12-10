use crate::model::ApiEndpoint;
use openidea_plugin::search::{SearchItem, SearchPage, SearchTarget};
use openidea_plugin::{Location, Position, Range};

pub fn search_endpoints(endpoints: &[ApiEndpoint], query: &str, limit: usize) -> SearchPage {
    let q = query.trim().to_lowercase();
    let mut scored: Vec<(i32, &ApiEndpoint)> = Vec::new();

    for ep in endpoints {
        if q.is_empty() {
            scored.push((0, ep));
            continue;
        }
        if let Some(score) = score_endpoint(ep, &q) {
            scored.push((score, ep));
        }
    }

    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.path.len().cmp(&b.1.path.len()))
            .then_with(|| a.1.module.cmp(&b.1.module))
            .then_with(|| a.1.path.cmp(&b.1.path))
    });

    let total = scored.len();
    let items = scored
        .into_iter()
        .take(limit)
        .enumerate()
        .map(|(idx, (_, ep))| format_search_item(ep, idx))
        .collect();

    SearchPage {
        items,
        has_more: total > limit,
    }
}

fn score_endpoint(ep: &ApiEndpoint, q: &str) -> Option<i32> {
    let path_l = ep.path.to_lowercase();
    let summary_l = ep.summary.to_lowercase();
    let ctrl_l = ep.controller.to_lowercase();
    let ctrl_sum_l = ep.controller_summary.to_lowercase();
    let method_l = ep.method_name.to_lowercase();
    let module_l = ep.module.to_lowercase();
    let http_l = ep.http_method.to_lowercase();

    // Support space-separated multi-token queries (e.g. "post token openapi")
    let tokens: Vec<&str> = q.split_whitespace().collect();
    if tokens.len() > 1 {
        let combined = format!("{http_l} {path_l} {summary_l} {ctrl_sum_l} {ctrl_l} {method_l} {module_l}");
        if !tokens.iter().all(|t| combined.contains(t)) {
            return None;
        }
        let mut s = 50;
        if path_l.contains(tokens.last().unwrap_or(&"")) {
            s += 40;
        }
        return Some(s);
    }

    if path_l == q {
        return Some(1000);
    }
    if path_l.starts_with(q) {
        return Some(800);
    }
    if path_l.contains(q) {
        return Some(600);
    }
    if summary_l.contains(q) {
        return Some(450);
    }
    if ctrl_sum_l.contains(q) {
        return Some(360);
    }
    if method_l.contains(q) || ctrl_l.contains(q) {
        return Some(300);
    }
    if module_l.contains(q) || http_l == q {
        return Some(150);
    }
    if fuzzy_subsequence(&path_l, q) {
        return Some(100);
    }
    None
}

fn fuzzy_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = needle.chars();
    let Some(mut cur) = chars.next() else {
        return true;
    };
    for h in haystack.chars() {
        if h == cur {
            if let Some(next) = chars.next() {
                cur = next;
            } else {
                return true;
            }
        }
    }
    false
}

fn sanitize_search_text(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_search_item(ep: &ApiEndpoint, idx: usize) -> SearchItem {
    let short_method = match ep.http_method.as_str() {
        "GET" => "G",
        "POST" => "P",
        "PUT" => "U",
        "DELETE" => "D",
        other => other,
    };
    let clean_summary = sanitize_search_text(&ep.summary);
    let title = if clean_summary.is_empty() {
        format!("[{short_method}] {}", ep.path)
    } else {
        format!("[{short_method}] {}  {}", clean_summary, ep.path)
    };
    let description = Some(format!(
        "{}  ·  {}#{}",
        ep.module, ep.controller, ep.method_name
    ));
    SearchItem {
        id: format!("{idx}:{}", ep.id),
        title,
        description,
        target: SearchTarget::Location(Location {
            path: ep.file_path.clone(),
            range: Range::new(
                Position::new(ep.line, ep.column),
                Position::new(ep.line, ep.column),
            ),
        }),
    }
}
