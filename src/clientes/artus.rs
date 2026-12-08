use reqwest::Client;
use reqwest::Url;
use serde::Deserialize;

/// Credenciales de un cliente (una cuenta de la API de Artus).
#[derive(Debug, Clone, Default)]
pub struct CredencialesCliente {
    /// Identificador corto del cliente (por ejemplo, "AUTOSUR").
    pub identificador: String,
    /// Dirección base de la API del cliente.
    pub direccion_api: String,
    /// Identificador de cliente que entrega el servidor de Artus.
    pub identificador_cliente: String,
    /// Secreto de cliente que entrega el servidor de Artus.
    pub secreto_cliente: String,
}

impl CredencialesCliente {
    pub fn nuevo(identificador: &str) -> Self {
        Self {
            identificador: identificador.to_string(),
            ..Default::default()
        }
    }

    /// Inicio de sesión OAuth 2.0 `client_credentials` contra
    /// `<servidor>/artus/.../oauth/token.php`.
    /// Devuelve el token de acceso (Bearer, válido 1 hora).
    pub async fn iniciar_sesion(&self, cliente_http: &Client) -> Result<String, String> {
        let base = self
            .direccion_api
            .split("/api/v1")
            .next()
            .unwrap_or(&self.direccion_api)
            .trim_end_matches('/');
        let direccion_del_token = format!("{base}/oauth/token.php");

        let direccion_analizada = Url::parse(&self.direccion_api)
            .map_err(|error| format!("Dirección inválida '{}': {error}", self.direccion_api))?;
        let servidor = direccion_analizada
            .host_str()
            .ok_or_else(|| format!("Sin servidor en '{}'", self.direccion_api))?;
        let recurso = format!("{}://{}/api/v1", direccion_analizada.scheme(), servidor);

        let respuesta = cliente_http
            .post(&direccion_del_token)
            .basic_auth(&self.identificador_cliente, Some(&self.secreto_cliente))
            .form(&[
                ("grant_type", "client_credentials"),
                ("scope", "api:read api:query"),
                ("resource", recurso.as_str()),
            ])
            .send()
            .await
            .map_err(|error| {
                format!("Error de red al pedir el token ({direccion_del_token}): {error}")
            })?;

        let estado = respuesta.status();
        if !estado.is_success() {
            let cuerpo = respuesta.text().await.unwrap_or_default();
            return Err(format!("Token {estado}: {}", recortar(&cuerpo)));
        }

        let respuesta_del_token: RespuestaDelToken = respuesta
            .json()
            .await
            .map_err(|error| format!("Respuesta del token con formato inválido: {error}"))?;
        Ok(respuesta_del_token.token_de_acceso)
    }

    /// Catálogo de cubos del cliente (`codegen.php?lang=ts`).
    pub async fn catalogo(
        &self,
        cliente_http: &Client,
        token_de_acceso: &str,
    ) -> Result<String, String> {
        let direccion = format!(
            "{}/codegen.php?lang=ts",
            self.direccion_api.trim_end_matches('/')
        );
        let respuesta = cliente_http
            .get(&direccion)
            .bearer_auth(token_de_acceso)
            .send()
            .await
            .map_err(|error| format!("Error de red en el catálogo: {error}"))?;

        let estado = respuesta.status();
        let texto = respuesta.text().await.unwrap_or_default();
        if !estado.is_success() {
            return Err(format!("Catálogo {estado}: {}", recortar(&texto)));
        }
        Ok(texto)
    }
}

#[derive(Deserialize)]
struct RespuestaDelToken {
    #[serde(rename = "access_token")]
    token_de_acceso: String,
}

/// Un cubo del catálogo: nombre, clave numérica e identificador.
pub type CuboDelCatalogo = (String, u64, String);

/// Extrae los cubos del `codegen.php`. Las líneas de cubo van a exactamente
/// dos espacios: `  Nombre: { clave: N, slug: "slug", Dimensiones: {`.
/// Las dimensiones e indicadores van a cuatro espacios, así que se descartan.
pub fn extraer_cubos(catalogo: &str) -> Vec<CuboDelCatalogo> {
    let mut cubos = Vec::new();
    for linea in catalogo.lines() {
        if let Some(cubo) = extraer_cubo_de_linea(linea) {
            cubos.push(cubo);
        }
    }
    cubos.sort_by_key(|(_, clave, _)| *clave);
    cubos
}

fn extraer_cubo_de_linea(linea: &str) -> Option<CuboDelCatalogo> {
    let resto = linea.strip_prefix("  ")?;
    // Debe ser una indentación de exactamente dos espacios (no dimensiones ni indicadores).
    if resto.starts_with(' ') {
        return None;
    }
    let (nombre, despues_de_la_clave) = resto.split_once(": { clave: ")?;
    if nombre.is_empty()
        || !nombre
            .chars()
            .all(|caracter| caracter.is_alphanumeric() || caracter == '_')
    {
        return None;
    }
    let (clave_texto, despues_de_la_clave) = despues_de_la_clave.split_once(',')?;
    let clave: u64 = clave_texto.trim().parse().ok()?;
    let despues_de_la_clave = despues_de_la_clave.trim_start();
    let resto_identificador = despues_de_la_clave.strip_prefix("slug: \"")?;
    let (identificador, _) = resto_identificador.split_once('"')?;
    Some((nombre.to_string(), clave, identificador.to_string()))
}

/// Lee el repositorio del encabezado del catálogo
/// (`/* Repositorio: fbm_bmd_0255 | Fecha: ... */`).
pub fn repositorio_de_catalogo(catalogo: &str) -> Option<String> {
    for linea in catalogo.lines().take(3) {
        if let Some(indice) = linea.find("Repositorio:") {
            let resto = &linea[indice + "Repositorio:".len()..];
            let repositorio = resto.split('|').next()?.trim();
            if !repositorio.is_empty() {
                return Some(repositorio.to_string());
            }
        }
    }
    None
}

fn recortar(texto: &str) -> String {
    let texto_sin_espacios = texto.trim();
    if texto_sin_espacios.chars().count() > 200 {
        let recortado: String = texto_sin_espacios.chars().take(200).collect();
        format!("{recortado}…")
    } else {
        texto_sin_espacios.to_string()
    }
}
