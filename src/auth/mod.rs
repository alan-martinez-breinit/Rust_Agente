//! Autenticación contra la API de Artus de cada cliente: lectura de credenciales
//! del `.env` y obtención del token OAuth2 (`client_credentials`).

pub mod backend;

use std::collections::BTreeMap;
use std::env;

use reqwest::{Client, Url};
use serde::Deserialize;

/// Credenciales de un cliente (bloque `CLIENTE_<ID>_*` del `.env`).
#[derive(Debug, Clone)]
pub struct Credenciales {
    pub identificador: String,
    pub direccion_api: String,
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Default)]
struct CamposParciales {
    api_url: String,
    client_id: String,
    client_secret: String,
}

/// Lee los `CLIENTE_<ID>_{API_URL,CLIENT_ID,CLIENT_SECRET}` del entorno.
/// Ignora `BACKEND_*` y los clientes con algún campo vacío.
pub fn credenciales_desde_el_entorno() -> Vec<Credenciales> {
    let mut mapa: BTreeMap<String, CamposParciales> = BTreeMap::new();

    for (clave, valor) in env::vars() {
        if clave.starts_with("BACKEND_") {
            continue;
        }
        let Some(resto) = clave.strip_prefix("CLIENTE_") else {
            continue;
        };
        let valor = valor.trim().to_string();

        let (identificador, campo) = if let Some(id) = resto.strip_suffix("_API_URL") {
            (id, 0)
        } else if let Some(id) = resto.strip_suffix("_CLIENT_ID") {
            (id, 1)
        } else if let Some(id) = resto.strip_suffix("_CLIENT_SECRET") {
            (id, 2)
        } else {
            continue;
        };

        let entrada = mapa.entry(identificador.to_string()).or_default();
        match campo {
            0 => entrada.api_url = valor,
            1 => entrada.client_id = valor,
            _ => entrada.client_secret = valor,
        }
    }

    mapa.into_iter()
        .filter(|(_, campos)| {
            !campos.api_url.is_empty()
                && !campos.client_id.is_empty()
                && !campos.client_secret.is_empty()
        })
        .map(|(identificador, campos)| Credenciales {
            identificador,
            direccion_api: campos.api_url,
            client_id: campos.client_id,
            client_secret: campos.client_secret,
        })
        .collect()
}

#[derive(Deserialize)]
struct RespuestaDelToken {
    access_token: String,
}

impl Credenciales {
    /// OAuth2 `client_credentials`. Devuelve el token (Bearer, 1 hora).
    pub async fn iniciar_sesion(&self, http: &Client) -> Result<String, String> {
        let t = std::time::Instant::now();
        let host = Url::parse(&self.direccion_api).ok().and_then(|u| u.host_str().map(str::to_string));
        if let Some(host) = &host {
            crate::traza::fijar_host(host);
        }
        let resultado = self.iniciar_sesion_sin_traza(http).await;
        let detalle = match (&resultado, host) {
            (Ok(_), Some(host)) => format!("credenciales de {} (.env) → token OAuth2 en {host}", self.identificador),
            (Ok(_), None) => format!("credenciales de {} (.env) → token OAuth2", self.identificador),
            (Err(error), _) => format!("error: {error}"),
        };
        crate::traza::registrar_paso("Login (.env → token OAuth2)", t.elapsed(), Some(detalle));
        resultado
    }

    async fn iniciar_sesion_sin_traza(&self, http: &Client) -> Result<String, String> {
        let url = Url::parse(&self.direccion_api)
            .map_err(|error| format!("dirección inválida '{}': {error}", self.direccion_api))?;
        let host = url
            .host_str()
            .ok_or_else(|| format!("sin servidor en '{}'", self.direccion_api))?;
        let recurso = format!("{}://{}/api/v1", url.scheme(), host);

        let base = self
            .direccion_api
            .split("/api/v1")
            .next()
            .unwrap_or(&self.direccion_api)
            .trim_end_matches('/');
        let direccion_del_token = format!("{base}/oauth/token.php");

        let respuesta = http
            .post(&direccion_del_token)
            .basic_auth(&self.client_id, Some(&self.client_secret))
            .form(&[
                ("grant_type", "client_credentials"),
                ("scope", "api:read api:query"),
                ("resource", recurso.as_str()),
            ])
            .send()
            .await
            .map_err(|error| format!("error de red al pedir el token: {error}"))?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!("token {estado}: {}", recortar(&cuerpo)));
        }
        let token: RespuestaDelToken = respuesta
            .json()
            .await
            .map_err(|error| format!("respuesta del token con formato inválido: {error}"))?;
        Ok(token.access_token)
    }
}

fn recortar(texto: &str) -> String {
    let texto = texto.trim();
    if texto.chars().count() > 200 {
        let corto: String = texto.chars().take(200).collect();
        format!("{corto}…")
    } else {
        texto.to_string()
    }
}
