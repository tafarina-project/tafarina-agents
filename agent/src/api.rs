use std::error::Error;
use std::io;
use std::time::{Duration, SystemTime};

use reqwest::blocking::{Client, Response};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::config::AgentConfig;
use crate::identity::AgentIdentity;
use crate::report::{EnrollRequest, Report};
use crate::tls;

/// Un appel qui n'a pas abouti.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// 401 : jeton d'enrôlement refusé, ou identité d'agent révoquée.
    Refused,
    /// 429 : réessayer après le délai indiqué.
    TooMany(Option<Duration>),
    /// 400, 413 : le rapport ne passera pas tel quel ; inutile d'insister avant l'intervalle.
    Rejected(u16, Option<String>),
    /// Réseau, certificat, 5xx : nouvelle tentative à délai croissant.
    Failed(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReportResponse {
    interval_hours: Option<i64>,
}

#[derive(Deserialize)]
struct ErrorResponse {
    message: Option<String>,
}

/// Appels de l'agent à Tafarina (CFG-59, CFG-60) : `POST api/agent/enroll` avec le jeton, puis
/// `POST api/agent/report` avec l'en-tête `Authorization: Agent <id>.<secret>`. L'agent appelle,
/// il n'écoute jamais, et ne suit aucune redirection.
pub struct AgentApi {
    client: Client,
    server: Url,
}

impl AgentApi {
    pub fn new(config: &AgentConfig) -> Result<Self, String> {
        let client = Client::builder()
            .tls_backend_preconfigured(tls::client_config(config.ca_file.as_deref())?)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| "client HTTPS impossible à préparer")?;
        Ok(Self { client, server: config.server.clone() })
    }

    pub fn enroll(&self, request: &EnrollRequest) -> Result<AgentIdentity, Failure> {
        let response = self.post("api/agent/enroll", request, None)?;
        let identity: AgentIdentity = read(response)?;
        if identity.is_valid() { Ok(identity) } else { Err(Failure::Failed("réponse d'enrôlement incomplète".into())) }
    }

    /// Dépose un rapport ; rend l'intervalle de l'API, en heures.
    pub fn report(&self, identity: &AgentIdentity, report: &Report) -> Result<Option<i64>, Failure> {
        let response = self.post("api/agent/report", report, Some(identity))?;
        Ok(read::<Option<ReportResponse>>(response)?.and_then(|body| body.interval_hours))
    }

    fn post(&self, path: &str, body: &impl Serialize, identity: Option<&AgentIdentity>) -> Result<Response, Failure> {
        let url = self.server.join(path).map_err(|_| Failure::Failed("adresse invalide".into()))?;
        let body = serde_json::to_vec(body).map_err(|_| Failure::Failed("rapport impossible à écrire".into()))?;
        let mut request = self.client.post(url).header(CONTENT_TYPE, "application/json; charset=utf-8").body(body);
        if let Some(identity) = identity {
            request = request.header(AUTHORIZATION, identity.authorization());
        }
        let response = request.send().map_err(|e| Failure::Failed(describe(&e).into()))?;
        match response.status().as_u16() {
            200..=299 => Ok(response),
            401 => Err(Failure::Refused),
            429 => {
                let header = response.headers().get(RETRY_AFTER).and_then(|value| value.to_str().ok());
                Err(Failure::TooMany(header.and_then(|value| retry_after(value, SystemTime::now()))))
            }
            status @ (400 | 413) => Err(Failure::Rejected(status, read::<ErrorResponse>(response).ok().and_then(|e| e.message))),
            status => Err(Failure::Failed(format!("HTTP {status}"))),
        }
    }
}

fn read<T: for<'a> Deserialize<'a>>(response: Response) -> Result<T, Failure> {
    let body = response.bytes().map_err(|e| Failure::Failed(describe(&e).into()))?;
    serde_json::from_slice(&body).map_err(|_| Failure::Failed("réponse illisible".into()))
}

/// `Retry-After` : un nombre de secondes, ou une date.
fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u32>() {
        return Some(Duration::from_secs(seconds.into()));
    }
    httpdate::parse_http_date(value).ok().map(|date| date.duration_since(now).unwrap_or_default())
}

/// Motif d'un échec, sans contenu de requête (ni jeton, ni secret).
fn describe(error: &reqwest::Error) -> &'static str {
    let tls = tls_error(error);
    match tls {
        Some(rustls::Error::InvalidCertificate(_)) => "certificat du serveur refusé",
        _ if error.is_timeout() => "délai dépassé",
        Some(_) => "échange TLS impossible",
        None if chain(error).any(|e| e.to_string().contains("dns error")) => "nom du serveur introuvable",
        None if error.is_connect() => "connexion impossible",
        None => "échange interrompu",
    }
}

fn chain<'a>(error: &'a (dyn Error + 'static)) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    std::iter::successors(Some(error), |&e| match e.downcast_ref::<io::Error>().and_then(io::Error::get_ref) {
        // `source` d'une erreur d'entrée-sortie saute celle qu'elle enveloppe.
        Some(inner) => Some(inner as &(dyn Error + 'static)),
        None => e.source(),
    })
}

fn tls_error(error: &reqwest::Error) -> Option<&rustls::Error> {
    chain(error).find_map(|e| e.downcast_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfg_61_delai_en_secondes_ou_en_date() {
        let now = httpdate::parse_http_date("Tue, 29 Dec 2026 10:00:00 GMT").unwrap();
        assert_eq!(retry_after(" 900 ", now), Some(Duration::from_secs(900)));
        assert_eq!(retry_after("Tue, 29 Dec 2026 10:20:00 GMT", now), Some(Duration::from_secs(1200)));
        assert_eq!(retry_after("Tue, 29 Dec 2026 09:00:00 GMT", now), Some(Duration::ZERO));
        assert_eq!(retry_after("bientôt", now), None);
    }
}
