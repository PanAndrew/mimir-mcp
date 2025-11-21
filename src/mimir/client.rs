use crate::config::MimirConfig;
use crate::proto;
use anyhow::{Context, Result};
use prost::Message;
use reqwest::Client;
use snap::raw::{Decoder, Encoder};
use std::time::Duration;
use std::collections::HashMap;

pub struct MimirClient {
    client: Client,
    config: MimirConfig,
}

impl MimirClient {
    pub fn new(config: MimirConfig) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(config.timeout_seconds))
            .build()
            .context("Failed to create HTTP client")?;

        Ok(Self { client, config })
    }

    pub async fn query_samples(
        &self,
        request: proto::ReadRequest,
    ) -> Result<proto::ReadResponse> {
        let url = format!("{}{}", self.config.url, self.config.remote_read_endpoint);

        let mut req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/x-protobuf")
            .header("Accept", "application/x-protobuf");

        // Add X-Scope-OrgID header if configured
        if let Some(ref org_id) = self.config.org_id {
            req_builder = req_builder.header("X-Scope-OrgID", org_id);
        }

        // Encode protobuf request
        let mut buf = Vec::new();
        request
            .encode(&mut buf)
            .context("Failed to encode ReadRequest")?;

        // Compress with Snappy
        let mut encoder = Encoder::new();
        let compressed = encoder
            .compress_vec(&buf)
            .context("Failed to compress request with Snappy")?;

        let response = req_builder
            .body(compressed)
            .send()
            .await
            .context("Failed to send request to Mimir")?;

        let status = response.status();
        let body = response
            .bytes()
            .await
            .context("Failed to read response body")?;

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}: {}",
                status,
                String::from_utf8_lossy(&body)
            );
        }

        // Decompress Snappy response
        let mut decoder = Decoder::new();
        let decompressed = decoder
            .decompress_vec(&body)
            .context("Failed to decompress response with Snappy")?;

        let read_response = proto::ReadResponse::decode(decompressed.as_ref())
            .context("Failed to decode ReadResponse")?;

        Ok(read_response)
    }

    pub async fn list_labels(
        &self,
        request_body: HashMap<String, String>,
    ) -> Result<serde_json::Value> {
        let url = format!("{}{}", self.config.url, self.config.list_labels_endpoint);

        let mut req_builder = self
            .client
            .post(&url)
            .header("Accept", "application/json")
            .form(&request_body);

        // Add X-Scope-OrgID header if configured
        if let Some(ref org_id) = self.config.org_id {
            req_builder = req_builder.header("X-Scope-OrgID", org_id);
        }

        let response = req_builder
            .send()
            .await
            .context("Failed to send request to Mimir")?;

        let status = response.status();
        // let response_body = response
        //     .text()
        //     .await
        //     .context("Failed to read response body")?;

        let response_body = response
            .json::<serde_json::Value>()
            .await
            .context("Failed to parse response body as JSON")?;

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}: {}",
                status,
                response_body
            );
        }

        Ok(response_body)
    }

    pub async fn list_label_values(
        &self,
        label_name: &str,
        request_body: HashMap<String, String>,
    ) -> Result<serde_json::Value> {
        
        if !self.config.list_label_values_endpoint.contains("{}"){
            anyhow::bail!(
                "Mimir list_label_values_endpoint is not configured properly: missing '{{}}' placeholder for label name"
            );
        }
        
        let endpoint = self
            .config
            .list_label_values_endpoint
            .replace("{}", label_name);
        let url = format!("{}{}", self.config.url, endpoint);

        let mut req_builder = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .form(&request_body);

        // Add X-Scope-OrgID header if configured
        if let Some(ref org_id) = self.config.org_id {
            req_builder = req_builder.header("X-Scope-OrgID", org_id);
        }

        let response = req_builder
            .send()
            .await
            .context("Failed to send request to Mimir")?;

        let status = response.status();
        // let response_body = response
        //     .text()
        //     .await
        //     .context("Failed to read response body")?;

        let response_body = response
            .json::<serde_json::Value>()
            .await
            .context("Failed to parse response body as JSON")?;

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}: {}",
                status,
                response_body
            );
        }

        Ok(response_body)
    }

    pub fn get_tenant_name(&self) -> Option<String> {
        self.config.org_id.clone()
    }

    pub async fn query_streamed_chunks(
        &self,
        request: proto::ReadRequest,
    ) -> Result<Vec<proto::ChunkedReadResponse>> {
        let url = format!("{}{}", self.config.url, self.config.remote_read_endpoint);

        let mut req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/x-protobuf")
            .header(
                "Accept",
                "application/x-streamed-protobuf; proto=prometheus.ChunkedReadResponse",
            );

        // Add X-Scope-OrgID header if configured
        if let Some(ref org_id) = self.config.org_id {
            req_builder = req_builder.header("X-Scope-OrgID", org_id);
        }

        // Encode protobuf request
        let mut buf = Vec::new();
        request
            .encode(&mut buf)
            .context("Failed to encode ReadRequest")?;

        // Compress with Snappy
        let mut encoder = Encoder::new();
        let compressed = encoder
            .compress_vec(&buf)
            .context("Failed to compress request with Snappy")?;

        let response = req_builder
            .body(compressed)
            .send()
            .await
            .context("Failed to send request to Mimir")?;

        let status = response.status();
        let body = response
            .bytes()
            .await
            .context("Failed to read response body")?;

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}: {}",
                status,
                String::from_utf8_lossy(&body)
            );
        }

        // Decompress Snappy response
        let mut decoder = Decoder::new();
        let decompressed = decoder
            .decompress_vec(&body)
            .context("Failed to decompress response with Snappy")?;

        // Parse streamed chunked responses
        // The response is a stream of length-prefixed ChunkedReadResponse messages
        let mut chunks = Vec::new();

        // If empty response, return empty chunks
        if decompressed.is_empty() {
            return Ok(chunks);
        }

        let data: &[u8] = decompressed.as_ref();

        // Try to detect if Mimir returned regular ReadResponse instead of streamed chunks
        // If we can parse it as ReadResponse, Mimir doesn't support streamed chunks
        if let Ok(read_response) = proto::ReadResponse::decode(data) {
            // Mimir returned Samples format instead of streamed chunks
            // Convert ReadResponse to ChunkedReadResponse format for compatibility
            anyhow::bail!(
                "Mimir returned SAMPLES format instead of STREAMED_XOR_CHUNKS. \
                This Mimir instance may not support streamed chunks. \
                Found {} query results with {} total time series.",
                read_response.results.len(),
                read_response.results.iter().map(|r| r.timeseries.len()).sum::<usize>()
            );
        }

        // Parse as streamed chunks
        let mut offset = 0;

        while offset < data.len() {
            // Read varint length prefix
            let (length, bytes_read) =
                decode_varint(&data[offset..]).context("Failed to decode varint length")?;
            offset += bytes_read;

            // Read the message
            if offset + length > data.len() {
                anyhow::bail!(
                    "Incomplete chunked message: offset={}, length={}, data_len={}, remaining={}",
                    offset,
                    length,
                    data.len(),
                    data.len() - offset
                );
            }

            let chunk = proto::ChunkedReadResponse::decode(&data[offset..offset + length])
                .context("Failed to decode ChunkedReadResponse")?;
            chunks.push(chunk);
            offset += length;
        }

        Ok(chunks)
    }
}

// Helper function to decode varint from bytes
fn decode_varint(data: &[u8]) -> Result<(usize, usize)> {
    let mut result: u64 = 0;
    let mut shift = 0;
    let mut bytes_read = 0;

    for &byte in data.iter().take(10) {
        bytes_read += 1;
        result |= ((byte & 0x7F) as u64) << shift;

        if byte & 0x80 == 0 {
            return Ok((result as usize, bytes_read));
        }

        shift += 7;
    }

    anyhow::bail!("Invalid varint encoding")
}
