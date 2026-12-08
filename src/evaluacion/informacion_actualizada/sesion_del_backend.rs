//! Sesión contra el backend DCA.
//!
//! Única responsabilidad: iniciar sesión con `BACKEND_*` y tener a mano las
//! cuentas del monitor con los cubos que carga cada una.

use std::collections::BTreeMap;

use reqwest::Client;

use super::api_del_backend::consultar_cuentas_del_backend;
use crate::autenticacion::AutenticacionDelBackend;

/// Sesión abierta contra el backend: token de la cookie y catálogo de cuentas.
pub struct SesionDelBackend {
    pub autenticacion: AutenticacionDelBackend,
    pub token_de_sesion: String,
    pub cuentas_del_backend: Vec<String>,
    cubos_por_cuenta: BTreeMap<String, Vec<String>>,
}

impl SesionDelBackend {
    /// Inicia sesión con `BACKEND_*` y lee las cuentas del monitor. Si las
    /// cuentas no se pueden leer, la sesión sigue en pie pero la evaluación se
    /// omitirá con un aviso (no se inventan calificaciones).
    pub async fn abrir(cliente_http: &Client) -> Result<Self, String> {
        let autenticacion = AutenticacionDelBackend::desde_el_entorno()?;
        let token_de_sesion = autenticacion.iniciar_sesion(cliente_http).await?;

        let (cuentas_del_backend, cubos_por_cuenta) =
            match consultar_cuentas_del_backend(cliente_http, &autenticacion, &token_de_sesion).await
            {
                Ok((cuentas, cubos)) => (cuentas, cubos),
                Err(error) => {
                    eprintln!("Backend DCA: no se pudieron leer las cuentas: {error}");
                    (Vec::new(), BTreeMap::new())
                }
            };

        Ok(Self {
            autenticacion,
            token_de_sesion,
            cuentas_del_backend,
            cubos_por_cuenta,
        })
    }

    /// Cubos que la cuenta carga en el backend; `None` si la cuenta no vino en
    /// las opciones del monitor.
    pub(crate) fn cubos_de_la_cuenta(&self, cuenta: &str) -> Option<&[String]> {
        self.cubos_por_cuenta.get(cuenta).map(Vec::as_slice)
    }
}
