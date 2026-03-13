use crate::config::{Config, McpConfig};
use crate::mimir::{MimirClient, ProtoQueryBuilder, ReadRequestBuilder, ProtoQueryResponse, LabelListResponse, RestQueryResponse};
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
use tracing::info;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use toon_format::{encode_default};
use uuid::Uuid;
use tokio::fs;

/// Parameters for querying Mimir metrics with Protobuf
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProtoQueryMimirRequest {
    /// The metric name to query (e.g., 'up', 'http_requests_total')
    pub metric_name: String,
    /// Start timestamp in milliseconds since Unix epoch
    pub start_time_ms: u64,
    /// End timestamp in milliseconds since Unix epoch
    pub end_time_ms: u64,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
}

/// Parameters for querying Mimir metrics with PromQL
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RestQueryMimirRequest {
    /// The PromQL query to execute
    pub query: String,
    /// Start timestamp in seconds since Unix epoch
    pub start_time: u64,
    /// End timestamp in seconds since Unix epoch
    pub end_time: u64,
    /// The step size in seconds (optional, format e.g. "15s" or float number of seconds, defaults to ceil((end_time - start_time) / 11000) )
    pub step: Option<String>,
    /// Query evaluation timeout (optional, defaults to and is capped by the value of the -query.timeout flag, format e.g. "30s")
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout: Option<String>,
    /// Maximum number of returned series (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Parameters for listing Mimir metrics
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListMetricsRequest {
    /// How many hours back to search for metrics (defaults to 24)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours_back: Option<u64>,
}

/// Parameters for listing Mimir labels
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListLabelsRequest {
    /// Start timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<u64>,
    /// End timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time_ms: Option<u64>,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
    /// Maximum number of labels to return (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Parameters for listing Mimir label values
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ListLabelValuesRequest {
    /// Start timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ms: Option<u64>,
    /// End timestamp in milliseconds since Unix epoch (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_time_ms: Option<u64>,
    /// Additional label matchers as JSON object (optional, e.g., {"job": "api"})
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_matchers: Option<String>,
    /// Maximum number of labels to return (optional)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// The label name to get values for
    pub label_name: String,
}

#[derive(Clone)]
pub struct MimirMcpServer {
    client: Arc<MimirClient>,
    tool_router: ToolRouter<Self>,
    mcp_conf: McpConfig
}

#[tool_router]
impl MimirMcpServer {
    pub async fn new(config: Config) -> anyhow::Result<Self> {
        let mimir_client = MimirClient::new(config.mimir.clone())?;

        Ok(Self {
            client: Arc::new(mimir_client),
            tool_router: Self::tool_router(),
            mcp_conf: config.mcp
        })
    }

    /// Query Mimir for time series data for long period
    #[tool(description = "Query Mimir for time series data for long period using PromQL-style label matchers. Returns path to file with time series in JSON format.")]
    async fn mimir_query_long_period(
        &self,
        Parameters(params): Parameters<ProtoQueryMimirRequest>,
    ) -> Result<CallToolResult, McpError> {
        info!("Received Mimir long period query parameters: {:?}", params);

        if params.start_time_ms == 0 || params.end_time_ms == 0 {
            return Err(McpError::invalid_request("Start time and end time must be non-zero", None));
        }

        if params.start_time_ms >= params.end_time_ms {
            return Err(McpError::invalid_request("Start time must be before end time", None));
        }

        let start_ms = params.start_time_ms;
        let end_ms = params.end_time_ms;

        if params.metric_name.is_empty() {
            return Err(McpError::invalid_request("Metric name must be provided", None));
        }

        // Build query with label matchers
        let mut query_builder = ProtoQueryBuilder::new(start_ms, end_ms)
            .match_equal("__name__", &params.metric_name);

        // Parse additional label matchers if provided
        if let Some(matchers_json) = params.label_matchers
            && let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&matchers_json) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        query_builder = query_builder.match_equal(&label, value_str);
                    }
                }
        }

        let query = query_builder.build();
        let request = ReadRequestBuilder::new()
            .add_query(query)
            .add_streamed_xor_chunks_response_type()
            .build();

        // Execute query
        let response = self.client.query_streamed_chunks(request)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir long period query failed: {}", e), None))?;

        let query_response = ProtoQueryResponse::from_read_response(response);

        let summary = format!(
            "Found {} time series with {} total samples",
            query_response.results.len(),
            query_response.results.iter().map(|r| r.samples.len()).sum::<usize>()
        );

        // // Convert to TOON
        // let response_str = encode_default(&query_response)
        //     .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        // Convert to JSON
        let query_response_str = serde_json::to_string_pretty(&query_response)
            .map_err(|e| McpError::internal_error(format!("JSON encoding failed: {}", e), None))?;

        // Generate unique filename uuid
        let uuid = Uuid::new_v4();
        // let filename = format!("/tmp/mimir_query_response_{}.toon", uuid);
        let filename = format!("/tmp/mimir_query_response_{}.json", uuid);

        std::fs::write(&filename, query_response_str)
            .map_err(|e| McpError::internal_error(format!("Failed to write to file: {}", e), None))?;

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("The response to the request can be found at: {}", filename)),
        ]))
    }

    /// Query Mimir for time series data using PromQL syntax
    #[tool(description = "Query Mimir for time series data using PromQL syntax. Returns time series in TOON format.")]
    async fn mimir_promql_query(
        &self,
        Parameters(params): Parameters<RestQueryMimirRequest>,
    ) -> Result<CallToolResult, McpError> {
        info!("Received Mimir PromQL query parameters: {:?}", params);

        if params.query.is_empty() {
            return Err(McpError::invalid_request("Query must be provided", None));
        }

        if params.start_time == 0 || params.end_time == 0 {
            return Err(McpError::invalid_request("Start time and end time must be non-zero", None));
        }

        if params.start_time >= params.end_time {
            return Err(McpError::invalid_request("Start time must be before end time", None));
        }

        let mut request_body = RestBodyBuilder::new();

        request_body = request_body.query(params.query);

        request_body = request_body.start_time(params.start_time);

        request_body = request_body.end_time(params.end_time);

        if let Some(step) = params.step && !step.is_empty() {
            request_body = request_body.step(step);
        }
        else {
            let adjusted_step = (params.end_time - params.start_time).div_ceil(11000);
            request_body = request_body.step(adjusted_step.to_string());
        }

        if let Some(timeout) = params.timeout {
            request_body = request_body.timeout(timeout)
        }

        if let Some(limit) = params.limit {
            request_body = request_body.limit(limit);
        }

        let request_body = request_body.build();

        let response_body = self.client.query_promql(request_body)
            .await
            .map_err(|e| McpError::internal_error(format!("Mimir PromQL query failed: {}", e), None))?;

        let query_response: RestQueryResponse = serde_json::from_value(response_body)
            .map_err(|e| McpError::internal_error(format!("Failed to parse Mimir response: {}", e), None))?;

        let summary = format!(
            "Found {} time series with {} total samples",
            query_response.data.as_ref().unwrap().result.len(),
            query_response.data.as_ref().unwrap().result.iter().map(|r| r.values.len()).sum::<usize>()
        );

        let toon_str = encode_default(&query_response)
            .map_err(|e| McpError::internal_error(format!("Toon encoding failed: {}", e), None))?;

        Ok(CallToolResult::success(vec![
            Content::text(summary),
            Content::text(format!("```toon\n{}\n```", toon_str)),
        ]))
    }

    /// List available labels in Mimir
    #[tool(description = "List all labels names available in Mimir for a given time range.")]
    async fn mimir_list_labels(
        &self,
        Parameters(params): Parameters<ListLabelsRequest>,
    ) -> Result<CallToolResult, McpError> {
        info!("Received Mimir list labels parameters: {:?}", params);

        let mut request_body = RestBodyBuilder::new();

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_time(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_time(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers
            && let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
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
    }

    /// List available label values in Mimir
    #[tool(description = "List all label values available in Mimir for a given time range.")]
    async fn mimir_list_label_values(
        &self,
        Parameters(params): Parameters<ListLabelValuesRequest>,
    ) -> Result<CallToolResult, McpError> {
        info!("Received Mimir list label values parameters: {:?}", params);

        if params.label_name.is_empty() {
            return Err(McpError::invalid_request("Label name must be provided", None));
        }

        let mut request_body = RestBodyBuilder::new();

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_time(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_time(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers
            && let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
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
    }

    /// List all available metrics in Mimir
    #[tool(description = "List all metric names available in Mimir for a given time range.")]
    async fn mimir_list_metrics(
        &self,
        Parameters(params): Parameters<ListLabelsRequest>,
    ) -> Result<CallToolResult, McpError> {
        info!("Received Mimir list metrics parameters: {:?}", params);

        let label_name = "__name__".to_string();
        let mut request_body = RestBodyBuilder::new();

        if let Some(start_ms) = params.start_time_ms {
            request_body = request_body.start_time(start_ms);
        }

        if let Some(end_ms) = params.end_time_ms {
            request_body = request_body.end_time(end_ms);
        }

        if let Some(label_matchers) = params.label_matchers
            && let Ok(matchers) = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&label_matchers) {
                for (label, value) in matchers {
                    if let Some(value_str) = value.as_str() {
                        request_body = request_body.add_matcher(label, value_str.to_string());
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

    /// Helper function to get the current timestamp in seconds
    #[tool(description = "Get the current timestamp in seconds since Unix epoch.")]
    async fn get_current_timestamp_seconds(
        &self,
    ) -> Result<CallToolResult, McpError> {
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| McpError::internal_error(format!("Failed to get current time: {}", e), None))?
            .as_secs();

        Ok(CallToolResult::success(vec![
            Content::text(format!("Current timestamp (seconds since Unix epoch): {}", now_s)),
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

    async fn read_file_content(&self, path: String) -> Result<String, std::io::Error> {
        fs::read_to_string(path).await
    }
}

#[tool_handler]
impl rmcp::ServerHandler for MimirMcpServer {
    fn get_info(&self) -> ServerInfo {
        ServerInfo {
            protocol_version: ProtocolVersion::V_2025_06_18,
            capabilities: ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .build(),
            server_info: Implementation::from_build_env(),
            instructions: Some("Mimir MCP Server - Provides tools to query data samples, \
            list labels, label values, metrics from a Mimir backend. \
            This tools allows also to get current timestamp in milliseconds or seconds since Unix epoch.".to_string()),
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

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParam>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, McpError> {
        info!("Listing prompts of Mimir MCP");
        Ok(ListPromptsResult {
            prompts: vec![
                Prompt::new(
                    "how_to_use_promql_and_analyse_weight_metric_data",
                    Some("Instructions on how to use PromQL syntax in requests in order to analyse `weight` metric data."),
                    None
                )
            ],
            next_cursor: None,
            meta: None
        })
    }

    async fn get_prompt(
        &self,
        GetPromptRequestParam {name, arguments: _}: GetPromptRequestParam,
        _context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResult, McpError> {
        info!("Getting prompt: {}", name);
        match name.as_str() {
            "how_to_use_promql_and_analyse_weight_metric_data" => {

                let path_to_prompt_file = self.mcp_conf.prompt_path.clone();
                let prompt_instructions =
                    self.read_file_content(path_to_prompt_file)
                        .await
                        .map_err(|e| McpError::internal_error(format!("Failed to read file with prompt instructions: {}", e), None))?;

                Ok(GetPromptResult {
                    description: None,
                    messages: vec![
                        PromptMessage::new_text(
                            PromptMessageRole::Assistant,
                            prompt_instructions
                        )
                    ],
                })
            }
            _ => Err(McpError::invalid_params(
                "Prompt not found",
                Some(serde_json::json!({
                    "name": name
                })),
            )),
        }
    }
}