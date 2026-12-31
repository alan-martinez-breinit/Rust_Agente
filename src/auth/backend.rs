//! Inicio de sesión contra el backend DCA (variables `BACKEND_*` del `.env`).
//! El token viaja en la cookie `dca_sesion` de la respuesta.

use std::env;

use reqwest::{Client, StatusCode};
use reqwest::header::{ACCEPT, HeaderMap, SET_COOKIE};
use serde::Serialize;

const NOMBRE_DE_LA_COOKIE: &str = "dca_sesion";

const INTENTOS_DE_INICIO: u32 = 6;
/// El límite del backend es por minuto.
const ESPERA_ENTRE_INICIOS: std::time::Duration = std::time::Duration::from_secs(61);

/// Credenciales del backend DCA.
#[derive(Debug, Clone)]
pub struct BackendCredenciales {
    pub direccion: String,
    pub correo: String,
    pub contrasena: String,
}

#[derive(Serialize)]
struct SolicitudDeInicio<'a> {
    email: &'a str,
    password: &'a str,
}

impl BackendCredenciales {
    /// Lee `BACKEND_URL`, `BACKEND_EMAIL` y `BACKEND_PASSWORD`.
    pub fn desde_el_entorno() -> Result<Self, String> {
        let direccion = requerir("BACKEND_URL")?;
        let correo = requerir("BACKEND_EMAIL")?;
        let contrasena = requerir("BACKEND_PASSWORD")?;
        Ok(Self {
            direccion: direccion.trim_end_matches('/').to_string(),
            correo,
            contrasena,
        })
    }

    /// Inicia sesión y devuelve el valor de la cookie `dca_sesion`.
    pub async fn iniciar_sesion(&self, http: &Client) -> Result<String, String> {
        let url = format!("{}/api/auth/login", self.direccion);
        // En paralelo arrancan muchos procesos a la vez y el backend limita los inicios de sesión por minuto: sin
        // reintentar, los rechazados no envían sus evaluaciones.
        let mut intentos = 1;
        let respuesta = loop {
            let respuesta = http
                .post(&url)
                .header(ACCEPT, "application/json")
                .json(&SolicitudDeInicio {
                    email: &self.correo,
                    password: &self.contrasena,
                })
                .send()
                .await
                .map_err(|error| format!("error de red en el inicio de sesión del backend: {error}"))?;
            if respuesta.status() != StatusCode::TOO_MANY_REQUESTS || intentos == INTENTOS_DE_INICIO {
                break respuesta;
            }
            intentos += 1;
            println!("Backend DCA: demasiados inicios de sesión; reintento {intentos} de {INTENTOS_DE_INICIO} en un minuto.");
            tokio::time::sleep(ESPERA_ENTRE_INICIOS).await;
        };

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!(
                "inicio de sesión del backend fallido ({estado}): {}",
                recortar(&cuerpo)
            ));
        }
        extraer_cookie(respuesta.headers())
    }
}

/// Cabecera `Cookie` con el token de sesión.
pub fn cookie_de_sesion(token: &str) -> String {
    format!("{NOMBRE_DE_LA_COOKIE}={token}")
}

fn extraer_cookie(cabeceras: &HeaderMap) -> Result<String, String> {
    let prefijo = format!("{NOMBRE_DE_LA_COOKIE}=");
    for valor in cabeceras.get_all(SET_COOKIE).iter() {
        let Ok(texto) = valor.to_str() else {
            continue;
        };
        for parte in texto.split(';') {
            if let Some(token) = parte.trim().strip_prefix(&prefijo) {
                if !token.is_empty() {
                    return Ok(token.to_string());
                }
            }
        }
    }
    Err(format!(
        "la respuesta del backend no trae la cookie `{NOMBRE_DE_LA_COOKIE}`"
    ))
}

fn requerir(clave: &str) -> Result<String, String> {
    let valor = env::var(clave).map_err(|_| format!("falta la variable `{clave}`"))?;
    if valor.trim().is_empty() {
        return Err(format!("la variable `{clave}` está vacía"));
    }
    Ok(valor)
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
