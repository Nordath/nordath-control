// Copyright (C) 2026 Nordath. SPDX-License-Identifier: GPL-3.0-only
//! The one way the setup fetches things. Everything that downloads takes an [`Http`], so the tests serve their files from memory.

use std::io::Read;
use std::time::Duration;

pub struct HttpResponse {
    pub status: u16,
    pub content_length: Option<u64>,
    pub body: Box<dyn Read + Send>,
}

pub trait Http: Send + Sync {
    /// A GET. A status other than 2xx is an answer, not an error; `Err` means the server could not be reached.
    fn get(&self, url: &str) -> Result<HttpResponse, String>;
}

pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new(user_agent: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .user_agent(user_agent)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .build();
        UreqHttp { agent: config.into() }
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str) -> Result<HttpResponse, String> {
        let response = self.agent.get(url).call().map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let content_length = response
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let body = response.into_body().into_reader();
        Ok(HttpResponse {
            status,
            content_length,
            body: Box::new(body),
        })
    }
}
