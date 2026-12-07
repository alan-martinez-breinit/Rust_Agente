use dotenvy::dotenv;
use std::env;

fn main() {
    // Carga las variables del archivo .env en el entorno del proceso.
    // En producción (sin archivo .env) se usan variables de entorno del sistema.
    dotenv().ok();

    // --- Configuración del backend ---
    let backend_url = env::var("BACKEND_URL").unwrap_or_default();
    let backend_email = env::var("BACKEND_EMAIL").unwrap_or_default();
    let backend_password = env::var("BACKEND_PASSWORD").unwrap_or_default();

    println!("=== Configuración cargada desde .env ===");
    println!("Backend URL:      {backend_url}");
    println!("Backend Email:    {backend_email}");
    println!("Backend Password: {}", mask(&backend_password));
    println!();

    // --- Ejemplo: leer un cliente específico (ACASA) ---
    let acasa_url = env::var("CLIENTE_ACASA_API_URL").unwrap_or_default();
    let acasa_id = env::var("CLIENTE_ACASA_CLIENT_ID").unwrap_or_default();
    let acasa_secret = env::var("CLIENTE_ACASA_CLIENT_SECRET").unwrap_or_default();

    println!("=== Cliente ACASA ===");
    println!("API URL:       {acasa_url}");
    println!("Client ID:     {acasa_id}");
    println!("Client Secret: {}", mask(&acasa_secret));
    println!("========================================");
}

/// Oculta parcialmente un secreto para no exponerlo en logs.
/// Muestra solo los últimos 4 caracteres.
fn mask(secret: &str) -> String {
    if secret.is_empty() {
        return "(no configurado)".to_string();
    }
    if secret.len() <= 4 {
        return "*".repeat(secret.len());
    }
    let visible = &secret[secret.len() - 4..];
    format!("{}{}", "*".repeat(secret.len() - 4), visible)
}
