use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub mimir: MimirConfig,
    pub mcp: McpConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MimirConfig {
    pub url: String,
    #[serde(default = "default_remote_read_endpoint")]
    pub remote_read_endpoint: String,
    #[serde(default = "default_query_range_endpoint")]
    pub query_range_endpoint: String,
    #[serde(default = "default_list_labels_endpoint")]
    pub list_labels_endpoint: String,
    #[serde(default = "default_list_label_values_endpoint")]
    pub list_label_values_endpoint: String,
    pub org_id: Option<String>,
    #[serde(default = "default_timeout_seconds")]
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    #[serde(default = "default_bind_address")]
    pub bind_address: String,
    pub server_name: String,
    pub version: String,
    pub prompt_path: String
}

fn default_remote_read_endpoint() -> String {
    "/prometheus/api/v1/read".to_string()
}

fn default_query_range_endpoint() -> String {
    "/prometheus/api/v1/query_range".to_string()
}

fn default_list_labels_endpoint() -> String {
    "/prometheus/api/v1/labels".to_string()
}

fn default_list_label_values_endpoint() -> String {
    "/prometheus/api/v1/label/{}/values".to_string()
}

fn default_timeout_seconds() -> u64 {
    60
}

fn default_bind_address() -> String {
    "0.0.0.0:8060".to_string()
}

impl Config {
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self> {
        let content = fs::read_to_string(path.as_ref())
            .context("Failed to read config file")?;

        let config: Config = toml::from_str(&content)
            .context("Failed to parse config file")?;

        Ok(config)
    }

    pub fn mimir_full_url(&self) -> String {
        format!("{}{}", self.mimir.url, self.mimir.remote_read_endpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mimir_full_url() {
        let config = Config {
            mimir: MimirConfig {
                url: "http://localhost:9009".to_string(),
                remote_read_endpoint: "/prometheus/api/v1/read".to_string(),
                query_range_endpoint: "/prometheus/api/v1/query_range".to_string(),
                list_labels_endpoint: "/prometheus/api/v1/labels".to_string(),
                list_label_values_endpoint: "/prometheus/api/v1/label/{}/values".to_string(),
                org_id: None,
                timeout_seconds: 60,
            },
            mcp: McpConfig {
                bind_address: "0.0.0.0:8020".to_string(),
                server_name: "test".to_string(),
                version: "0.1.0".to_string(),
                prompt_path: "./prompt_description.txt".to_string()
            },
        };

        assert_eq!(
            config.mimir_full_url(),
            "http://localhost:9009/prometheus/api/v1/read"
        );
    }
}
