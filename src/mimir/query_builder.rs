use crate::proto;

pub struct QueryBuilder {
    start_ms: i64,
    end_ms: i64,
    matchers: Vec<proto::LabelMatcher>,
}

impl QueryBuilder {
    pub fn new(start_ms: i64, end_ms: i64) -> Self {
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
            start_timestamp_ms: self.start_ms,
            end_timestamp_ms: self.end_ms,
            matchers: self.matchers,
            hints: None,
        }
    }
}

pub struct ReadRequestBuilder {
    queries: Vec<proto::Query>,
}

impl ReadRequestBuilder {
    pub fn new() -> Self {
        Self {
            queries: Vec::new(),
        }
    }

    pub fn add_query(mut self, query: proto::Query) -> Self {
        self.queries.push(query);
        self
    }

    pub fn build(self) -> proto::ReadRequest {
        proto::ReadRequest {
            queries: self.queries,
            // Leave accepted_response_types empty - the Accept header controls the response type
            // Per Prometheus spec: "on an empty accepted list, the SAMPLES response type is assumed"
            accepted_response_types: Vec::new(),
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
        let query = QueryBuilder::new(1000, 2000)
            .match_equal("__name__", "http_requests_total")
            .match_equal("job", "api")
            .build();

        assert_eq!(query.start_timestamp_ms, 1000);
        assert_eq!(query.end_timestamp_ms, 2000);
        assert_eq!(query.matchers.len(), 2);
        assert_eq!(query.matchers[0].name, "__name__");
        assert_eq!(query.matchers[0].value, "http_requests_total");
    }

    #[test]
    fn test_read_request_builder() {
        let query = QueryBuilder::new(1000, 2000)
            .match_equal("__name__", "cpu_usage")
            .build();

        let request = ReadRequestBuilder::new()
            .add_query(query)
            .build();

        assert_eq!(request.queries.len(), 1);
    }
}
