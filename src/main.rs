mod autenticacion;
mod clientes;
mod evaluacion;

use dotenvy::dotenv;
use reqwest::Client;

#[tokio::main]
async fn main() {
    dotenv().ok();

    // El backend exige un agente de usuario: se fija por defecto en el cliente HTTP.
    let cliente_http = Client::builder()
        .user_agent(autenticacion::AGENTE_DE_USUARIO_DEL_NAVEGADOR)
        .build()
        .expect("no se pudo construir el cliente HTTP");

    // 1) Sesión del backend DCA con las credenciales BACKEND_* del .env.
    //    No aborta si falla: es independiente de los clientes de Artus.
    let sesion_del_backend = match evaluacion::SesionDelBackend::abrir(&cliente_http).await {
        Ok(sesion) => {
            println!(
                "Backend DCA: inicio de sesión correcto ({} caracteres, {} cuentas).",
                sesion.token_de_sesion.chars().count(),
                sesion.cuentas_del_backend.len()
            );
            Some(sesion)
        }
        Err(error) => {
            eprintln!("Backend DCA: {error}");
            None
        }
    };

    // 2) Inicio de sesión y catálogo de cubos de cada cliente (CLIENTE_* del .env).
    println!();
    if let Err(error) = clientes::exportar_todos(&cliente_http, sesion_del_backend.as_ref()).await {
        eprintln!("Error al exportar clientes: {error}");
        std::process::exit(1);
    }
}
