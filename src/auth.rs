use reqwest::Client;
use reqwest::header::{HeaderMap, ACCEPT, SET_COOKIE, USER_AGENT};
use serde::Serialize;
use std::env;

/// User-Agent de navegador. El backend rechaza con 403 las solicitudes sin UA
/// (o con UA de escáner). reqwest no envía UA por defecto, así que hay que ponerlo.
pub const BROWSER_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Nombre de la cookie HttpOnly donde el backend entrega el JWT de sesión.
pub const SESSION_COOKIE_NAME: &str = "dca_sesion";

#[derive(Debug, Clone)]
pub struct BackendAuth {
    pub url: String,
    pub email: String,
    pub password: String,
}

#[derive(Serialize)]
struct LoginRequest<'a> {
    email: &'a str,
    password: &'a str,
}

impl BackendAuth {
    pub fn from_env() -> Result<Self, String> {
        let url = require_var("BACKEND_URL")?;
        let email = require_var("BACKEND_EMAIL")?;
        let password = require_var("BACKEND_PASSWORD")?;

        Ok(Self {
            url: url.trim_end_matches('/').to_string(),
            email,
            password,
        })
    }

    /// Inicia sesión y devuelve el JWT de sesión (el valor de la cookie `dca_sesion`).
    pub async fn login(&self, client: &Client) -> Result<String, String> {
        let endpoint = format!("{}/api/auth/login", self.url);
        let payload = LoginRequest {
            email: &self.email,
            password: &self.password,
        };

        let response = client
            .post(&endpoint)
            .header(USER_AGENT, BROWSER_USER_AGENT)
            .header(ACCEPT, "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("Error de red en login ({endpoint}): {e}"))?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(format!("Login fallido ({status}): {body}"));
        }

        // El token NO viene en el cuerpo JSON (que solo trae `expires_at`);
        // viaja en la cabecera `Set-Cookie: dca_sesion=<JWT>`.
        extract_session_cookie(response.headers())
    }
}

/// Extrae el valor de la cookie `dca_sesion` de las cabeceras `Set-Cookie`.
fn extract_session_cookie(headers: &HeaderMap) -> Result<String, String> {
    let prefix = format!("{SESSION_COOKIE_NAME}=");
    for value in headers.get_all(SET_COOKIE).iter() {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            if let Some(token) = part.trim().strip_prefix(&prefix) {
                if !token.is_empty() {
                    return Ok(token.to_string());
                }
            }
        }
    }
    Err(format!(
        "La respuesta de login no incluyó la cookie `{SESSION_COOKIE_NAME}`"
    ))
}

fn require_var(key: &str) -> Result<String, String> {
    let val = env::var(key).map_err(|_| format!("Falta la variable `{key}`"))?;
    if val.trim().is_empty() {
        return Err(format!("La variable `{key}` está vacía"));
    }
    Ok(val)
}
