//! Ritmo de las peticiones: una pausa corta antes de cada solicitud de un ciclo,
//! para no saturar a los servidores cuando el agente corra con todos los clientes.
//!
//! `PAUSA_ENTRE_PETICIONES_MS` la ajusta (por omisión 150 ms; `0` la quita).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const PAUSA_POR_OMISION_MS: u64 = 150;

/// Peticiones de lectura hechas hasta ahora (cada una pasa por la pausa).
static PETICIONES: AtomicUsize = AtomicUsize::new(0);

/// Cuántas peticiones de lectura se han hecho; sirve para medir cuánto cuesta un cliente.
pub fn peticiones() -> usize {
    PETICIONES.load(Ordering::Relaxed)
}

/// Pausa configurada, leída una sola vez.
fn pausa_en_milisegundos() -> u64 {
    static VALOR: OnceLock<u64> = OnceLock::new();
    *VALOR.get_or_init(|| interpretar(std::env::var("PAUSA_ENTRE_PETICIONES_MS").ok().as_deref()))
}

fn interpretar(valor: Option<&str>) -> u64 {
    valor
        .and_then(|texto| texto.trim().parse::<u64>().ok())
        .unwrap_or(PAUSA_POR_OMISION_MS)
}

/// Espera la pausa configurada antes de la siguiente petición.
pub async fn pausa() {
    PETICIONES.fetch_add(1, Ordering::Relaxed);
    let milisegundos = pausa_en_milisegundos();
    if milisegundos > 0 {
        tokio::time::sleep(Duration::from_millis(milisegundos)).await;
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn por_omision_son_150_milisegundos() {
        assert_eq!(interpretar(None), 150);
    }

    #[test]
    fn se_puede_ajustar_o_quitar() {
        assert_eq!(interpretar(Some("500")), 500);
        assert_eq!(interpretar(Some(" 0 ")), 0);
    }

    #[test]
    fn un_valor_ilegible_usa_la_pausa_por_omision() {
        assert_eq!(interpretar(Some("rapido")), 150);
        assert_eq!(interpretar(Some("-3")), 150);
    }
}
