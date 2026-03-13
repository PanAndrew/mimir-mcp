use crate::proto::{self, read_request};

pub struct ProtoQueryBuilder {
    start_ms: u64,
    end_ms: u64,
    matchers: Vec<proto::LabelMatcher>,
}

impl ProtoQueryBuilder {
    pub fn new(start_ms: u64, end_ms: u64) -> Self {
        Self {
            start_ms,
            end_ms,
            matchers: Vec::new(),
        }
    }

    /// Add an exact match matcher (label = "value")
    pub fn match_equal(mut self, name: &str, value: &str) -> Self {
        self.matchers.push(proto::LabelMatcher {
            r#type: proto::label_matcher::Type::Eq as i32,
            name: name.to_string(),
            value: value.to_string(),
        });
        self
    }

    /// Add a not-equal matcher (label != "value")
    pub fn match_not_equal(mut self, name: &str, value: &str) -> Self {
        self.matchers.push(proto::LabelMatcher {
            r#type: proto::label_matcher::Type::Neq as i32,
            name: name.to_string(),
            value: value.to_string(),
        });
        self
    }

    /// Add a regex match matcher (label =~ "regex")
    pub fn match_regex(mut self, name: &str, regex: &str) -> Self {
        self.matchers.push(proto::LabelMatcher {
            r#type: proto::label_matcher::Type::Re as i32,
            name: name.to_string(),
            value: regex.to_string(),
        });
        self
    }

    /// Add a not-regex matcher (label !~ "regex")
    pub fn match_not_regex(mut self, name: &str, regex: &str) -> Self {
        self.matchers.push(proto::LabelMatcher {
            r#type: proto::label_matcher::Type::Nre as i32,
            name: name.to_string(),
            value: regex.to_string(),
        });
        self
    }

    pub fn build(self) -> proto::Query {
        proto::Query {
            start_timestamp_ms: self.start_ms as i64,
            end_timestamp_ms: self.end_ms as i64,
            matchers: self.matchers,
            hints: None,
        }
    }
}

pub struct ReadRequestBuilder {
    queries: Vec<proto::Query>,
    accepted_response_types: Vec<String>,
}

impl ReadRequestBuilder {
    pub fn new() -> Self {
        Self {
            queries: Vec::new(),
            accepted_response_types: Vec::new(),
        }
    }

    pub fn add_query(mut self, query: proto::Query) -> Self {
        self.queries.push(query);
        self
    }

    pub fn add_samples_response_type(mut self) -> Self {
        self.accepted_response_types
            .push((read_request::ResponseType::Samples as u8 as char).to_string());
        self
    }

    pub fn add_streamed_xor_chunks_response_type(mut self) -> Self {
        self.accepted_response_types
            .push((read_request::ResponseType::StreamedXorChunks as u8 as char).to_string());
        self
    }

    pub fn build(self) -> proto::ReadRequest {
        proto::ReadRequest {
            queries: self.queries,
            accepted_response_types: self.accepted_response_types,
        }
    }
}

impl Default for ReadRequestBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_query_builder() {
        let query = ProtoQueryBuilder::new(1000, 2000)
            .match_equal("__name__", "weight")
            .match_equal("instance", "abc")
            .build();

        assert_eq!(query.start_timestamp_ms, 1000);
        assert_eq!(query.end_timestamp_ms, 2000);
        assert_eq!(query.matchers.len(), 2);
        assert_eq!(query.matchers[0].name, "__name__");
        assert_eq!(query.matchers[0].value, "weight");
    }

    #[test]
    fn test_read_request_builder() {
        let query = ProtoQueryBuilder::new(1000, 2000)
            .match_equal("__name__", "up")
            .build();

        let request = ReadRequestBuilder::new()
            .add_query(query)
            .build();

        assert_eq!(request.queries.len(), 1);
    }
}
