use anyhow::{bail, Context, Result};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Deserialize)]
pub struct EstadoResp {
    pub visto: Option<u64>,
    pub recogida: bool,
    pub pc_visto: Option<u64>,
    pub pc_online: bool,
    pub admin: bool,
    pub ip: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IpResp {
    pub ip: Option<String>,
    pub edad: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CodigoResp {
    pub codigo: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CanjeInvitacionResp {
    pub clave: String,
}

#[derive(Debug, Clone, Serialize)]
struct CanjeVincularReq<'a> {
    codigo: &'a str,
    wg_pub: &'a str,
    ssh_pub: &'a str,
    nombre: &'a str,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VincularCanjeResp {
    pub ip_wg: String,
    pub server_wg_pub: Option<String>,
    pub endpoint_ip: Option<String>,
    pub endpoint_port: u16,
    pub usuario: String,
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
            .context("no se pudo crear el cliente HTTP")?;
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            client,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn estado(&self, token: &str) -> Result<EstadoResp> {
        let r = self
            .client
            .get(format!("{}/estado", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error consultando /estado")?;
        if !r.status().is_success() {
            bail!("HTTP {} al consultar /estado", r.status());
        }
        r.json().context("respuesta /estado no válida")
    }

    pub fn wake(&self, token: &str) -> Result<()> {
        let r = self
            .client
            .post(format!("{}/wake", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error llamando a /wake")?;
        if !r.status().is_success() {
            bail!("HTTP {} al encender el PC", r.status());
        }
        Ok(())
    }

    pub fn ip(&self, token: &str) -> Result<IpResp> {
        let r = self
            .client
            .get(format!("{}/ip", self.base_url))
            .bearer_auth(token)
            .send()
            .context("error consultando /ip")?;
        if !r.status().is_success() {
            bail!("HTTP {} al consultar /ip", r.status());
        }
        r.json().context("respuesta /ip no válida")
    }

    pub fn crear_invitacion(&self, admin_token: &str) -> Result<String> {
        let r = self
            .client
            .post(format!("{}/invitar", self.base_url))
            .bearer_auth(admin_token)
            .send()
            .context("error llamando a /invitar")?;
        if !r.status().is_success() {
            bail!("HTTP {} al crear invitación", r.status());
        }
        let resp: CodigoResp = r.json().context("respuesta /invitar no válida")?;
        Ok(resp.codigo)
    }

    pub fn canjear_invitacion(&self, codigo: &str) -> Result<String> {
        let r = self
            .client
            .post(format!("{}/canjear", self.base_url))
            .json(&serde_json::json!({ "codigo": codigo }))
            .send()
            .context("error llamando a /canjear")?;
        if !r.status().is_success() {
            bail!("código no válido o ya usado (HTTP {})", r.status());
        }
        let resp: CanjeInvitacionResp = r.json().context("respuesta /canjear no válida")?;
        Ok(resp.clave)
    }

    pub fn crear_codigo_vincular(&self, admin_token: &str) -> Result<String> {
        let r = self
            .client
            .post(format!("{}/vincular/crear", self.base_url))
            .bearer_auth(admin_token)
            .send()
            .context("error llamando a /vincular/crear")?;
        if !r.status().is_success() {
            bail!("HTTP {} al crear código SSH/WG", r.status());
        }
        let resp: CodigoResp = r.json().context("respuesta /vincular/crear no válida")?;
        Ok(resp.codigo)
    }

    pub fn canjear_vincular(
        &self,
        codigo: &str,
        wg_pub: &str,
        ssh_pub: &str,
        nombre: &str,
    ) -> Result<VincularCanjeResp> {
        let r = self
            .client
            .post(format!("{}/vincular/canjear", self.base_url))
            .json(&CanjeVincularReq {
                codigo,
                wg_pub,
                ssh_pub,
                nombre,
            })
            .send()
            .context("error llamando a /vincular/canjear")?;
        if !r.status().is_success() {
            bail!("código SSH/WG no válido o ya usado (HTTP {})", r.status());
        }
        r.json().context("respuesta /vincular/canjear no válida")
    }
}
