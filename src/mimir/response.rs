use crate::proto;
use crate::mimir::xor_decoder::XorChunkDecoder;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ResponseType {
    Samples,
    StreamedXORChunks,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResponse {
    pub results: Vec<TimeSeriesResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSeriesResult {
    pub metric: HashMap<String, String>,
    pub samples: Vec<SamplePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SamplePoint {
    pub timestamp: i64,
    pub value: f64,
}

impl QueryResponse {
    /// Convert from protobuf ReadResponse (Samples format)
    pub fn from_read_response(response: proto::ReadResponse) -> Self {
        let results = response
            .results
            .into_iter()
            .flat_map(|query_result| {
                query_result.timeseries.into_iter().map(|ts| {
                    TimeSeriesResult::from_timeseries(ts)
                })
            })
            .collect();

        QueryResponse { results }
    }

    /// Convert from protobuf ChunkedReadResponse (Streamed XOR Chunks format)
    pub fn from_chunked_responses(
        chunks: Vec<proto::ChunkedReadResponse>,
    ) -> Result<Self> {
        let mut results = Vec::new();

        for chunk_response in chunks {
            for chunked_series in chunk_response.chunked_series {
                let metric = chunked_series
                    .labels
                    .iter()
                    .map(|label| (label.name.clone(), label.value.clone()))
                    .collect();

                // Decode XOR chunks into samples
                let samples = decode_xor_chunks(&chunked_series.chunks)?;

                results.push(TimeSeriesResult { metric, samples });
            }
        }

        Ok(QueryResponse { results })
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self)
            .map_err(|e| anyhow::anyhow!("Failed to serialize to JSON: {}", e))
    }
}

impl TimeSeriesResult {
    fn from_timeseries(ts: proto::TimeSeries) -> Self {
        let metric = ts
            .labels
            .iter()
            .map(|label| (label.name.clone(), label.value.clone()))
            .collect();

        let samples = ts
            .samples
            .into_iter()
            .map(|sample| SamplePoint {
                timestamp: sample.timestamp,
                value: sample.value,
            })
            .collect();

        TimeSeriesResult { metric, samples }
    }
}

/// Decode XOR-encoded chunks into sample points using Gorilla compression algorithm
fn decode_xor_chunks(chunks: &[proto::Chunk]) -> Result<Vec<SamplePoint>> {
    let mut samples = Vec::new();

    for chunk in chunks {
        match chunk.r#type() {
            proto::chunk::Encoding::Xor => {
                // Decode the XOR chunk using the Gorilla algorithm
                let mut decoder = XorChunkDecoder::new(&chunk.data)
                    .map_err(|e| anyhow::anyhow!("Failed to create XOR decoder: {}", e))?;

                // Decode all samples from this chunk
                let chunk_samples = decoder.decode_all()
                    .map_err(|e| anyhow::anyhow!("Failed to decode XOR chunk: {}", e))?;

                // Convert to SamplePoint format
                for (timestamp, value) in chunk_samples {
                    samples.push(SamplePoint { timestamp, value });
                }
            }
            proto::chunk::Encoding::Unknown => {
                anyhow::bail!("Unknown chunk encoding");
            }
        }
    }

    Ok(samples)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelListResponse {
    pub data: Vec<String>
}