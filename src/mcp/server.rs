use crate::config::Config;
use crate::mimir::{MimirClient, QueryBuilder, ReadRequestBuilder, QueryResponse, LabelListResponse};
use crate::mimir::RestBodyBuilder;
use rmcp::{
    ErrorData as McpError,
    handler::server::{
        router::tool::ToolRouter,
        wrapper::Parameters,
    },
    model::*,
    service::RequestContext,
    RoleServer,
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use toon_format::{encode_default};

/// Parameters for querying Mimir metrics
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct QueryMimirRequest {
    /// The metric name to query (e.g., 'up', 'http_requests_total')
    pub metric_name: String,
    /// Start timestamp in milliseconds since Unix epoch (optional, defaults to 24 hours ago)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<i64>,
    /// End timestamp in milliseconds since Unix epoch (optional, defaults to now)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time_ms: Option<i64>,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
}

/// Parameters for listing Mimir metrics
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListMetricsRequest {
    /// How many hours back to search for metrics (defaults to 24)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours_back: Option<i64>,
}

/// Parameters for listing Mimir labels
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListLabelsRequest {
    /// Start timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<i64>,
    /// End timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time_ms: Option<i64>,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
    /// Maximum number of labels to return (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i32>,
}

/// Parameters for listing Mimir label values
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListLabelValuesRequest {
    /// Start timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<i64>,
    /// End timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time_ms: Option<i64>,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
    /// Maximum number of labels to return (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i32>,
    /// The label name to get values for
    pub label_name: String,
}

#[derive(Clone)]
pub struct MimirMcpServer {
    client: Arc<MimirClient>,
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl MimirMcpServer {
    pub fn new(config: Config) -> anyhow::Result<Self> {
        let mimir_client = MimirClient::new(config.mimir.clone())?;

        Ok(Self {
            client: Arc::new(mimir_client),
            tool_router: Self::tool_router(),
        })
    }

    /// Query Mimir for time series data
    #[tool(description = "Query Mimir for time series data using PromQL-style label matchers. Returns time series with samples in JSON format.")]
    async fn mimir_query(
        &self,
        Parameters(params): Parameters<QueryMimirRequest>,
    ) -> Result<CallToolResult, McpError> {
        // Calculate default time range if not provided
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| McpError::internal_error(format!("Failed to get current time: {}", e), None))?
            .as_millis() as i64;

        let end_ms = params.end_time_ms.unwrap_or(now_ms);
        let start_ms = params.start_time_ms.unwrap_or(end_ms - (24 * 60 * 60 * 1000)); // Default: last 24 hours

        if params.metric_name.is_empty() {
            return Err(McpError::invalid_request("Metric name must be provided", None));
        }

        // Build query with label matchers
        let mut query_builder = QueryBuilder::new(start_ms, end_ms)
            .match_equal("__name__", &params.metric_name);

        // Parse additional label matchers if provided
        if let Some(matchers_json) = params.label_matchers {
            if let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&matchers_json) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        query_builder = query_builder.match_equal(&label, value_str);
                    }
                }
            }
        }

        let query = query_builder.build();
        let request = ReadRequestBuilder::new()
            .add_query(query)
            .build();

        // Execute query
        let response = self.client.query_samples(request)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir query failed: {}", e), None))?;

        // Convert to JSON
        let query_response = QueryResponse::from_read_response(response);
        // let json_str = json_response.to_json()
        //     .map_err(|e| McpError::internal_error(format!("JSON serialization failed: {}", e), None))?;

        let summary = format!(
            "Found {} time series with {} total samples",
            query_response.results.len(),
            query_response.results.iter().map(|r| r.samples.len()).sum::<usize>()
        );

        // Convert to TOON
        let toon_str = encode_default(&query_response)
            .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("```toon\n{}\n```", toon_str)),
        ]))

        // Ok(CallToolResult::success(vec![
        //     Content::text(summary),
        //     Content::text(format!("```json\n{}\n```", json_str)),
        // ]))
    }


    /// List available labels in Mimir
    #[tool(description = "List all labels names available in Mimir for a given time range.")]
    async fn mimir_list_labels(
        &self,
        Parameters(params): Parameters<ListLabelsRequest>,
    ) -> Result<CallToolResult, McpError> {

        let mut request_body = RestBodyBuilder::new();

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_ms(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_ms(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers {
            if let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
                    }
                }
            }
        }

        if let Some(limit) = params.limit {
            request_body = request_body.limit(limit);
        }

        let request_body = request_body.build();

        let response_body = self.client.list_labels(request_body)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir list labels failed: {}", e), None))?;

        let label_list: LabelListResponse = serde_json::from_value(response_body)
            .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        let toon_str = encode_default(&label_list)
            .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        let summary = format!("Found {} labels", label_list.data.len());

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("```toon\n{}\n```", toon_str)),
        ]))

        // let labels: serde_json::Value = serde_json::from_str(&response_body)
        //     .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        // let response_body = serde_json::to_string_pretty(&labels)
        //     .map_err(|e| McpError::internal_error(format!("Failed to serialize labels to JSON: {}", e), None))?;

        // Ok(CallToolResult::success(vec![
        //     Content::text(format!("```json\n{}\n```", response_body)),
        // ]))
    }

    /// List available label values in Mimir
    #[tool(description = "List all label values available in Mimir for a given time range.")]
    async fn mimir_list_label_values(
        &self,
        Parameters(params): Parameters<ListLabelValuesRequest>,
    ) -> Result<CallToolResult, McpError> {

        if params.label_name.is_empty() {
            return Err(McpError::invalid_request("Label name must be provided", None));
        }

        let mut request_body = RestBodyBuilder::new().label_name(params.label_name.clone());

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_ms(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_ms(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers {
            if let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
                    }
                }
            }
        }

        if let Some(limit) = params.limit {
            request_body = request_body.limit(limit);
        }

        let request_body = request_body.build();

        let response_body = self.client.list_label_values(&params.label_name, request_body)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir list label values failed: {}", e), None))?;

        let label_list: LabelListResponse = serde_json::from_value(response_body)
            .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        let toon_str = encode_default(&label_list)
            .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        let summary = format!("Found {} values for label '{}'", label_list.data.len(), params.label_name);

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("```toon\n{}\n```", toon_str)),
        ]))

        // let labels: serde_json::Value = serde_json::from_str(&response_body)
        //     .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        // let response_body = serde_json::to_string_pretty(&labels)
        //     .map_err(|e| McpError::internal_error(format!("Failed to serialize labels to JSON: {}", e), None))?;

        // Ok(CallToolResult::success(vec![
        //     Content::text(format!("```json\n{}\n```", response_body)),
        // ]))
    }

    /// List all available metrics in Mimir
    #[tool(description = "List all metric names available in Mimir for a given time range.")]
    async fn mimir_list_metrics(
        &self,
        Parameters(params): Parameters<ListLabelsRequest>,
    ) -> Result<CallToolResult, McpError> {

        let label_name = "__name__".to_string();
        let mut request_body = RestBodyBuilder::new().label_name(label_name.clone());

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_ms(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_ms(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers {
            if let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
                    }
                }
            }
        }

        if let Some(limit) = params.limit {
            request_body = request_body.limit(limit);
        }

        let request_body = request_body.build();

        let response_body = self.client.list_label_values(&label_name, request_body)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir list label values failed: {}", e), None))?;

        let label_list: LabelListResponse = serde_json::from_value(response_body)
            .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        let toon_str = encode_default(&label_list)
            .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        let summary = format!("Found {} metrics", label_list.data.len());

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("```toon\n{}\n```", toon_str)),
        ]))

        // let response_str = serde_json::to_string_pretty(&response_body)
        //     .map_err(|e| McpError::internal_error(format!("Failed to serialize labels to JSON: {}", e), None))?;

        // Ok(CallToolResult::success(vec![
        //     Content::text(format!("```json\n{}\n```", response_str)),
        // ]))
    }

    /// Helper function to get the current timestamp in milliseconds
    #[tool(description = "Get the current timestamp in milliseconds since Unix epoch.")]
    async fn get_current_timestamp_ms(
        &self,
    ) -> Result<CallToolResult, McpError> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| McpError::internal_error(format!("Failed to get current time: {}", e), None))?
            .as_millis() as i64;

        Ok(CallToolResult::success(vec![
            Content::text(format!("Current timestamp (ms since Unix epoch): {}", now_ms)),
        ]))
    }

    /// Get supported tenant name
    #[tool(description = "Get the supported tenant name for Mimir backend.")]
    async fn get_supported_tenant_name(
        &self,
    ) -> Result<CallToolResult, McpError> {
        let tenant_name = if let Some(tenant) = self.client.get_tenant_name() {
            tenant
        } else {
            "no tenant configured".to_string()   
        };

        Ok(CallToolResult::success(vec![
            Content::text(format!("Supported tenant name: {}", tenant_name)),
        ]))
    }
}

#[tool_handler]
impl rmcp::ServerHandler for MimirMcpServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: ProtocolVersion::V_2025_06_18,
            capabilities: ServerCapabilities::builder()
                .enable_tools()
                .build(),
            server_info: Implementation::from_build_env(),
            instructions: Some("Mimir MCP Server - Provides tools to query data samples, \
            list labels, label values, metrics from a Mimir backend. \
            This tools allows also to get current timestamp in milliseconds since Unix epoch.".to_string()),
        }
    }

    async fn initialize(
        &self,
        _request: InitializeRequestParam,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, McpError> {
        if let Some(http_request_part) = context.extensions.get::<axum::http::request::Parts>() {
            let initialize_headers = &http_request_part.headers;
            let initialize_uri = &http_request_part.uri;
            tracing::info!(?initialize_headers, %initialize_uri, "initialize from http server");
        }
        Ok(self.get_info())
    }
}