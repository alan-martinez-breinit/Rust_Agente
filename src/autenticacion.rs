use reqwest::Client;
use reqwest::header::{HeaderMap, ACCEPT, SET_COOKIE, USER_AGENT};
use serde::Serialize;
use std::env;

/// Agente de usuario de navegador. El servidor rechaza con 403 las solicitudes
/// sin agente de usuario (o con el de un escáner). La biblioteca de peticiones
/// no envía uno por defecto, así que hay que ponerlo.
pub const AGENTE_DE_USUARIO_DEL_NAVEGADOR: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Nombre de la cookie de sesión donde el backend entrega el token de sesión.
pub const NOMBRE_DE_LA_COOKIE_DE_SESION: &str = "dca_sesion";

#[derive(Debug, Clone)]
pub struct AutenticacionDelBackend {
    pub direccion: String,
    pub correo: String,
    pub contrasena: String,
}

#[derive(Serialize)]
struct SolicitudDeInicioDeSesion<'a> {
    #[serde(rename = "email")]
    correo: &'a str,
    #[serde(rename = "password")]
    contrasena: &'a str,
}

impl AutenticacionDelBackend {
    pub fn desde_el_entorno() -> Result<Self, String> {
        let direccion = requerir_variable("BACKEND_URL")?;
        let correo = requerir_variable("BACKEND_EMAIL")?;
        let contrasena = requerir_variable("BACKEND_PASSWORD")?;

        Ok(Self {
            direccion: direccion.trim_end_matches('/').to_string(),
            correo,
            contrasena,
        })
    }

    /// Inicia sesión y devuelve el token de sesión (el valor de la cookie `dca_sesion`).
    pub async fn iniciar_sesion(&self, cliente_http: &Client) -> Result<String, String> {
        let direccion_del_endpoint = format!("{}/api/auth/login", self.direccion);
        let solicitud = SolicitudDeInicioDeSesion {
            correo: &self.correo,
            contrasena: &self.contrasena,
        };

        let respuesta = cliente_http
            .post(&direccion_del_endpoint)
            .header(USER_AGENT, AGENTE_DE_USUARIO_DEL_NAVEGADOR)
            .header(ACCEPT, "application/json")
            .json(&solicitud)
            .send()
            .await
            .map_err(|error| {
                format!("Error de red en el inicio de sesión ({direccion_del_endpoint}): {error}")
            })?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!("Inicio de sesión fallido ({estado}): {cuerpo}"));
        }

        // El token NO viene en el cuerpo JSON (que solo trae `expires_at`);
        // viaja en la cabecera `Set-Cookie: dca_sesion=<token>`.
        extraer_cookie_de_sesion(respuesta.headers())
    }
}

/// Extrae el valor de la cookie `dca_sesion` de las cabeceras `Set-Cookie`.
fn extraer_cookie_de_sesion(cabeceras: &HeaderMap) -> Result<String, String> {
    let prefijo = format!("{NOMBRE_DE_LA_COOKIE_DE_SESION}=");
    for valor in cabeceras.get_all(SET_COOKIE).iter() {
        let Ok(texto_de_cabecera) = valor.to_str() else {
            continue;
        };
        for parte in texto_de_cabecera.split(';') {
            if let Some(valor_de_la_cookie) = parte.trim().strip_prefix(&prefijo) {
                if !valor_de_la_cookie.is_empty() {
                    return Ok(valor_de_la_cookie.to_string());
                }
            }
        }
    }
    Err(format!(
        "La respuesta de inicio de sesión no incluyó la cookie `{NOMBRE_DE_LA_COOKIE_DE_SESION}`"
    ))
}

fn requerir_variable(clave: &str) -> Result<String, String> {
    let valor = env::var(clave).map_err(|_| format!("Falta la variable `{clave}`"))?;
    if valor.trim().is_empty() {
        return Err(format!("La variable `{clave}` está vacía"));
    }
    Ok(valor)
}
