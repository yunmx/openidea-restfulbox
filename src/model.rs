use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KeyValueItem {
    pub key: String,
    pub value: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiEndpoint {
    pub id: String,
    pub module: String,
    pub controller: String,
    pub controller_summary: String,
    pub method_name: String,
    pub http_method: String,
    pub path: String,
    pub summary: String,
    pub file_path: String,
    pub rel_path: String,
    pub line: u32,
    pub column: u32,
    pub framework: String,
    pub base_url: String,
    pub path_params: Vec<KeyValueItem>,
    pub query_params: Vec<KeyValueItem>,
    pub headers: Vec<KeyValueItem>,
    pub body_json: Option<String>,
    pub content_type: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectScanResult {
    pub project_root: String,
    pub project_name: String,
    pub default_base_url: String,
    pub endpoints: Vec<ApiEndpoint>,
    pub modules: Vec<String>,
    #[serde(default)]
    pub web_modules: Vec<String>,
    #[serde(default)]
    pub module_base_urls: BTreeMap<String, String>,
    pub elapsed_ms: u64,
}
