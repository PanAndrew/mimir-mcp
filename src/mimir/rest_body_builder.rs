use std::collections::HashMap;

pub struct RestBodyBuilder {
    start_ms: Option<i64>,
    end_ms: Option<i64>,
    matchers: Vec<String>,
    limit: Option<i32>,
    label_name: Option<String>,
}

impl RestBodyBuilder {
    pub fn new() -> Self {
        Self {
            start_ms: None,
            end_ms: None,
            matchers: Vec::new(),
            limit: None,
            label_name: None,
        }
    }

    pub fn start_ms(mut self, start_ms: i64) -> Self {
        self.start_ms = Some(start_ms);
        self
    }

    pub fn end_ms(mut self, end_ms: i64) -> Self {
        self.end_ms = Some(end_ms);
        self
    }

    pub fn add_matcher(mut self, name: String, value: String) -> Self {
        self.matchers.push(format!("{{{}={}}}", name, value));
        self
    }

    pub fn limit(mut self, limit: i32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn label_name(mut self, label_name: String) -> Self {
        self.label_name = Some(label_name);
        self
    }

    pub fn build(self) -> HashMap<String, String> {
        let mut params: HashMap<String, String> = HashMap::new();

        if let Some(start) = self.start_ms {
            params.insert("start".to_string(), start.to_string());
        }
        if let Some(end) = self.end_ms {
            params.insert("end".to_string(), end.to_string());
        }
        if !self.matchers.is_empty() {
            for matcher in self.matchers {
                params.insert("match[]".to_string(), matcher);
            }
        }
        if let Some(limit) = self.limit {
            params.insert("limit".to_string(), limit.to_string());
        }

        // let body = serde_json::to_string(&params)?;
        params
    }
}