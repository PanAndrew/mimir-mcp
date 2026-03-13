use crate::config::MimirConfig;
use crate::mimir::chunked_stream_decoder::{ChunkedStreamDecoder, decode_xor_chunks_to_samples};
use crate::proto;
use anyhow::{Context, Result};
use prost::Message;
use reqwest::Client;
use snap::raw::{Decoder, Encoder};
use std::time::Duration;
use futures_util::StreamExt;
use tracing::warn;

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

    #[inline]
    fn add_org_id_header(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if let Some(ref org_id) = self.config.org_id {
            builder.header("X-Scope-OrgID", org_id)
        } else {
            builder
        }
    }

    pub async fn query_samples(
        &self,
        request: proto::ReadRequest,
    ) -> Result<proto::ReadResponse> {
        let url = format!("{}{}", self.config.url, self.config.remote_read_endpoint);

        let req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/x-protobuf")
            .header("Accept", "application/x-protobuf");

        let req_builder = self.add_org_id_header(req_builder);

        // Encode protobuf request
        let mut buf = Vec::with_capacity(request.encoded_len());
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
        request_body: Vec<(String, String)>,
    ) -> Result<serde_json::Value> {
        let url = format!("{}{}", self.config.url, self.config.list_labels_endpoint);

        let req_builder = self
            .client
            .post(&url)
            .header("Accept", "application/json")
            .form(&request_body);

        let req_builder = self.add_org_id_header(req_builder);

        let response = req_builder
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

        let response_body = serde_json::from_slice::<serde_json::Value>(&body)
            .context("Failed to parse response body as JSON")?;

        Ok(response_body)
    }

    pub async fn list_label_values(
        &self,
        label_name: &str,
        request_body: Vec<(String, String)>,
    ) -> Result<serde_json::Value> {
        if !self.config.list_label_values_endpoint.contains("{}") {
            anyhow::bail!(
                "Mimir list_label_values_endpoint is not configured properly: missing '{{}}' placeholder for label name"
            );
        }

        let endpoint = self
            .config
            .list_label_values_endpoint
            .replace("{}", label_name);
        let url = format!("{}{}", self.config.url, endpoint);

        let req_builder = self
            .client
            .get(&url)
            .header("Accept", "application/json")
            .form(&request_body);

        let req_builder = self.add_org_id_header(req_builder);

        let response = req_builder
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

        let response_body = serde_json::from_slice::<serde_json::Value>(&body)
            .context("Failed to parse response body as JSON")?;

        Ok(response_body)
    }

    pub fn get_tenant_name(&self) -> Option<String> {
        self.config.org_id.clone()
    }

    pub async fn query_streamed_chunks(
        &self,
        request: proto::ReadRequest,
    ) -> Result<proto::ReadResponse> {
        let url = format!("{}{}", self.config.url, self.config.remote_read_endpoint);

        let req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/x-protobuf")
            .header(
                "Accept",
                "application/x-streamed-protobuf; proto=prometheus.ChunkedReadResponse",
            );

        let req_builder = self.add_org_id_header(req_builder);

        // Encode protobuf request
        let mut buf = Vec::with_capacity(request.encoded_len());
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

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}",
                status
            );
        }

        let results = (0..request.queries.len())
            .map(|_| proto::QueryResult::default())
            .collect();
        let mut read_response = proto::ReadResponse { results };

        let mut decoder = ChunkedStreamDecoder::new_default();
        let mut body = response.bytes_stream();

        while let Some(item) = body.next().await {
            let bytes = item.context("Failed to read bytes from response body")?;
            decoder.add_bytes(&bytes);

            // Parse all complete messages available in the buffer
            while let Some(chunked_msg) = decoder.try_parse_message()? {
                let query_idx = chunked_msg.query_index as usize;
                if query_idx >= read_response.results.len() {
                    return Err(anyhow::anyhow!(
                        "query_index {} out of bounds (have {} queries)",
                        query_idx,
                        read_response.results.len()
                    ));
                }

                // Process each series and its chunks
                for series in chunked_msg.chunked_series.iter() {
                    let all_samples = decode_xor_chunks_to_samples(series.chunks.iter())?;

                    let time_series = proto::TimeSeries {
                        labels: series.labels.clone(),
                        samples: all_samples,
                        exemplars: Vec::new(),
                        histograms: Vec::new(),
                    };

                    read_response.results[query_idx].timeseries.push(time_series);
                }
            }
        }

        if decoder.has_remaining_bytes() {
            warn!("Warning: {} bytes remaining in buffer after stream ended", decoder.unread_bytes());
        }

        Ok(read_response)
    }

    pub async fn query_promql(
        &self,
        request_body: Vec<(String, String)>,
    ) -> Result<serde_json::Value> {
        let url = format!("{}{}", self.config.url, self.config.query_range_endpoint);

        let req_builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .form(&request_body);

        let req_builder = self.add_org_id_header(req_builder);

        let response = req_builder
            .send()
            .await
            .context("Failed to send request to Mimir")?;

        let status = response.status();

        let body = response
            .bytes()
            .await
            .context("Failed to parse response body as JSON")?;

        if !status.is_success() {
            anyhow::bail!(
                "Mimir returned error status {}: {}",
                status,
                String::from_utf8_lossy(&body)
            );
        }

        let response_body = serde_json::from_slice::<serde_json::Value>(&body)
            .context("Failed to parse response body as JSON")?;

        Ok(response_body)
    }
}