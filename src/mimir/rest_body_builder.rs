pub struct RestBodyBuilder {
    query: Option<String>,
    start: Option<u64>,
    end: Option<u64>,
    step: Option<String>,
    timeout: Option<String>,
    matchers: Vec<String>,
    limit: Option<u32>
}

impl RestBodyBuilder {
    pub fn new() -> Self {
        Self {
            query: None,
            start: None,
            end: None,
            step: None,
            timeout: None,
            matchers: Vec::new(),
            limit: None
        }
    }

    pub fn query(mut self, query: String) -> Self {
        self.query = Some(query);
        self
    }

    pub fn start_time(mut self, start_ms: u64) -> Self {
        self.start = Some(start_ms);
        self
    }

    pub fn end_time(mut self, end_ms: u64) -> Self {
        self.end = Some(end_ms);
        self
    }

    pub fn step(mut self, step: String) -> Self {
        self.step = Some(step);
        self
    }

    pub fn timeout(mut self, timeout: String) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn add_matcher(mut self, name: String, value: String) -> Self {
        self.matchers.push(format!("{{{}={}}}", name, value));
        self
    }

    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn build(self) -> Vec<(String, String)> {
        let mut params: Vec<(String, String)> = Vec::new();

        if let Some(query) = self.query {
            params.push(("query".to_string(), query));
        }

        if let Some(start) = self.start {
            params.push(("start".to_string(), start.to_string()));
        }
        if let Some(end) = self.end {
            params.push(("end".to_string(), end.to_string()));
        }

        if let Some(step) = self.step {
            params.push(("step".to_string(), step));
        }

        if let Some(timeout) = self.timeout {
            params.push(("timeout".to_string(), timeout));
        }

        for matcher in self.matchers {
            params.push(("match[]".to_string(), matcher));
        }

        if let Some(limit) = self.limit {
            params.push(("limit".to_string(), limit.to_string()));
        }

        params
    }
}

impl Default for RestBodyBuilder {
    fn default() -> Self {
        Self::new()
    }
}