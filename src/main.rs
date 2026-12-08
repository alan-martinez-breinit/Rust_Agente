mod autenticacion;
mod clientes;
mod evaluacion;

use dotenvy::dotenv;
use reqwest::Client;

/// Agente de usuario de navegador: algunos servidores rechazan con 403 las
/// peticiones sin él y la biblioteca HTTP no envía ninguno por defecto.
const AGENTE_DE_USUARIO_DEL_NAVEGADOR: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

#[tokio::main]
async fn main() {
    dotenv().ok();

    let cliente_http = Client::builder()
        .user_agent(AGENTE_DE_USUARIO_DEL_NAVEGADOR)
        .build()
        .expect("no se pudo construir el cliente HTTP");

    // Sesión del backend DCA (DMS/ejecuciones). No aborta: es independiente de Artus.
    let sesion_del_backend = match evaluacion::SesionDelBackend::abrir(&cliente_http).await {
        Ok(sesion) => {
            println!(
                "Backend DCA: inicio de sesión correcto ({} cuentas).",
                sesion.cuentas_del_backend.len()
            );
            Some(sesion)
        }
        Err(error) => {
            eprintln!("Backend DCA: {error}");
            None
        }
    };

    // Inicio de sesión, catálogo de cubos y Criterio 1 de cada cliente
    // (credenciales CLIENTE_* del .env).
    if let Err(error) = clientes::exportar_todos(&cliente_http, sesion_del_backend.as_ref()).await {
        eprintln!("Error al exportar clientes: {error}");
        std::process::exit(1);
    }
}
