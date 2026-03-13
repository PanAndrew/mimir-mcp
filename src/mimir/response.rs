use crate::proto;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ResponseType {
    Samples,
    StreamedXORChunks,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtoQueryResponse {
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

impl ProtoQueryResponse {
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

        ProtoQueryResponse { results }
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LabelListResponse {
    pub data: Vec<String>
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestQueryResponse {
    pub data: Option<DataEntry>
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataEntry {
    #[serde(rename = "resultType")]
    pub result_type: String,
    pub result: Vec<MetricEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricEntry {
    #[serde(rename = "metric")]
    pub metrics: HashMap<String, String>,
    pub values: Vec<(i64, String)>,
}