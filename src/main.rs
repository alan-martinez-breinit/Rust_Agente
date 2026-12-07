mod auth;

use auth::BackendAuth;
use dotenvy::dotenv;
use reqwest::Client;

#[tokio::main]
async fn main() {
    dotenv().ok();

    let backend = match BackendAuth::from_env() {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("Error de configuración de backend: {e}");
            std::process::exit(1);
        }
    };

    // El backend exige User-Agent: se fija por defecto en el cliente.
    let client = Client::builder()
        .user_agent(auth::BROWSER_USER_AGENT)
        .build()
        .expect("no se pudo construir el cliente HTTP");

    match backend.login(&client).await {
        Ok(token) => {
            println!("Login exitoso. Token recibido ({} chars).", token.chars().count());
        }
        Err(e) => {
            eprintln!("Error en autenticación: {e}");
            std::process::exit(1);
        }
    }
}