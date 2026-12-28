use anyhow::{bail, Context, Result};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
pub struct StatusResp {
    pub seen: Option<u64>,
    pub picked_up: bool,
    pub pc_seen: Option<u64>,
    pub pc_online: bool,
    pub admin: bool,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub ip: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IpResp {
    pub ip: Option<String>,
    pub age: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CodeResp {
    pub code: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RedeemInviteResp {
    pub token: String,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub admin: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub event: String,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    pub detail: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct LogsResp {
    logs: Vec<LogEntry>,
}

#[derive(Debug, Clone, Serialize)]
struct RedeemPairingReq<'a> {
    code: &'a str,
    wg_pub: &'a str,
    ssh_pub: &'a str,
    name: &'a str,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PairingRedeemResp {
    pub wg_ip: String,
    pub server_wg_pub: Option<String>,
    pub endpoint_ip: Option<String>,
    pub endpoint_port: u16,
    pub user: String,
}

#[derive(Clone)]
pub struct WorkerClient {
    base_url: String,
    client: Client,
}

impl WorkerClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self> {
        let client = Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .context("failed to build HTTP client")?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn status(&self, token: &str) -> Result<StatusResp> {
        let r = self
            .client
            .get(format!("{}/status", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error calling /status")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /status", r.status());
        }
        r.json().context("invalid /status response")
    }

    pub fn wake(&self, token: &str) -> Result<()> {
        let r = self
            .client
            .post(format!("{}/wake", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error calling /wake")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /wake", r.status());
        }
        Ok(())
    }

    pub fn ip(&self, token: &str) -> Result<IpResp> {
        let r = self
            .client
            .get(format!("{}/ip", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error calling /ip")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /ip", r.status());
        }
        r.json().context("invalid /ip response")
    }

    pub fn create_invite(&self, admin_token: &str, name: &str, is_admin: bool) -> Result<String> {
        let r = self
            .client
            .post(format!("{}/invite", self.base_url))
            .bearer_auth(admin_token)
            .json(&serde_json::json!({
                "name": name.trim(),
                "admin": is_admin,
            }))
            .send()
            .context("error calling /invite")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /invite", r.status());
        }
        let resp: CodeResp = r.json().context("invalid /invite response")?;
        Ok(resp.code)
    }

    pub fn redeem_invite(&self, code: &str) -> Result<RedeemInviteResp> {
        let r = self
            .client
            .post(format!("{}/redeem", self.base_url))
            .json(&serde_json::json!({ "code": code }))
            .send()
            .context("error calling /redeem")?;
        if !r.status().is_success() {
            bail!("invalid or already used code (HTTP {})", r.status());
        }
        r.json().context("invalid /redeem response")
    }

    pub fn log_ssh(&self, token: &str, detail: &str) -> Result<()> {
        let r = self
            .client
            .post(format!("{}/log/ssh", self.base_url))
            .bearer_auth(token)
            .json(&serde_json::json!({ "detail": detail }))
            .send()
            .context("error calling /log/ssh")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /log/ssh", r.status());
        }
        Ok(())
    }

    pub fn logs(&self, admin_token: &str, limit: u32) -> Result<Vec<LogEntry>> {
        let r = self
            .client
            .get(format!("{}/logs?limit={limit}", self.base_url))
            .bearer_auth(admin_token)
            .send()
            .context("error calling /logs")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /logs", r.status());
        }
        let resp: LogsResp = r.json().context("invalid /logs response")?;
        Ok(resp.logs)
    }

    pub fn create_pairing_code(&self, admin_token: &str) -> Result<String> {
        let r = self
            .client
            .post(format!("{}/pair/create", self.base_url))
            .bearer_auth(admin_token)
            .send()
            .context("error calling /pair/create")?;
        if !r.status().is_success() {
            bail!("HTTP {} from /pair/create", r.status());
        }
        let resp: CodeResp = r.json().context("invalid /pair/create response")?;
        Ok(resp.code)
    }

    pub fn redeem_pairing(
        &self,
        code: &str,
        wg_pub: &str,
        ssh_pub: &str,
        name: &str,
    ) -> Result<PairingRedeemResp> {
        let r = self
            .client
            .post(format!("{}/pair/redeem", self.base_url))
            .json(&RedeemPairingReq {
                code,
                wg_pub,
                ssh_pub,
                name,
            })
            .send()
            .context("error calling /pair/redeem")?;
        if !r.status().is_success() {
            bail!("invalid or already used pairing code (HTTP {})", r.status());
        }
        r.json().context("invalid /pair/redeem response")
    }
}
