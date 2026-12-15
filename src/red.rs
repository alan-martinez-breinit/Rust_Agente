//! Ritmo de las peticiones: un limitador **global** que reparte los turnos de salida para no pasar del máximo que
//! acepta Artus (120 peticiones por minuto).
//!
//! Antes había una pausa fija de 150 ms antes de cada solicitud. Eso no limitaba nada real: con cuatro lecturas en
//! paralelo se podía pedir 400 veces por minuto y Artus respondía 429 en cadena. Cuando eso pasaba, los reintentos
//! (3 s × intento, hasta 5) dejaban la corrida bloqueada minutos y el criterio terminaba sin nota.
//!
//! Ahora cada solicitud **reserva su turno**: si el turno anterior fue hace menos de `intervalo`, espera hasta que
//! toque. El espaciado se decide al reservar, así que dos lecturas en paralelo no pueden salir a la vez.
//!
//! `PETICIONES_POR_MINUTO` ajusta el límite (por omisión 120). `PAUSA_ENTRE_PETICIONES_MS` sigue mandando si está
//! puesta: fija el intervalo en milisegundos y se salta el cálculo anterior.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Peticiones por minuto que acepta Artus.
const PETICIONES_POR_MINUTO: u64 = 120;

/// Peticiones de lectura hechas hasta ahora (cada una pasa por el limitador).
static PETICIONES: AtomicUsize = AtomicUsize::new(0);

/// Cuántas peticiones de lectura se han hecho; sirve para medir cuánto cuesta un cliente.
pub fn peticiones() -> usize {
    PETICIONES.load(Ordering::Relaxed)
}

/// Turno reservado por la última solicitud; nadie más puede salir antes de `turno + intervalo`.
static ULTIMO_TURNO: Mutex<Option<Instant>> = Mutex::new(None);

/// Intervalo entre solicitudes, leído una sola vez.
fn intervalo() -> Duration {
    static VALOR: OnceLock<u64> = OnceLock::new();
    Duration::from_millis(*VALOR.get_or_init(|| {
        interpretar(
            std::env::var("PAUSA_ENTRE_PETICIONES_MS").ok().as_deref(),
            std::env::var("PETICIONES_POR_MINUTO").ok().as_deref(),
        )
    }))
}

/// Un `PAUSA_ENTRE_PETICIONES_MS` legible manda; si no, el intervalo sale del máximo por minuto.
fn interpretar(pausa: Option<&str>, por_minuto: Option<&str>) -> u64 {
    if let Some(milisegundos) = pausa.and_then(|texto| texto.trim().parse::<u64>().ok()) {
        return milisegundos;
    }
    let limite = por_minuto
        .and_then(|texto| texto.trim().parse::<u64>().ok())
        .filter(|peticiones| *peticiones > 0)
        .unwrap_or(PETICIONES_POR_MINUTO);
    60_000 / limite
}

/// Hasta cuándo se detienen TODAS las peticiones tras un 429 de Artus.
static DETENIDAS_HASTA: Mutex<Option<Instant>> = Mutex::new(None);

/// Tras un 429: espera `3 × intento` segundos sin bloquear el hilo y detiene también a las demás lecturas en
/// paralelo, que si no seguirían golpeando a Artus y recibiendo más 429.
pub async fn esperar_por_429(intento: u32) {
    let hasta = Instant::now() + Duration::from_secs(u64::from(3 * intento));
    if let Ok(mut detenidas) = DETENIDAS_HASTA.lock() {
        if detenidas.is_none_or(|actual| actual < hasta) {
            *detenidas = Some(hasta);
        }
    }
    tokio::time::sleep_until(tokio::time::Instant::from_std(hasta)).await;
}

/// Si otra lectura recibió un 429, espera a que termine la detención.
async fn esperar_si_hay_detencion() {
    let hasta = DETENIDAS_HASTA.lock().ok().and_then(|detenidas| *detenidas);
    if let Some(hasta) = hasta {
        if hasta > Instant::now() {
            tokio::time::sleep_until(tokio::time::Instant::from_std(hasta)).await;
        }
    }
}

/// Reserva el siguiente turno y espera a que toque. Es el único punto de entrada: toda solicitud de lectura pasa
/// por aquí, así que el límite se cumple aunque las lecturas corran juntas.
pub async fn pausa() {
    esperar_si_hay_detencion().await;
    let intervalo = intervalo();
    let turno = {
        let mut ultimo = match ULTIMO_TURNO.lock() {
            Ok(guardia) => guardia,
            Err(envenenado) => envenenado.into_inner(),
        };
        let ahora = Instant::now();
        let turno = match *ultimo {
            Some(anterior) => (anterior + intervalo).max(ahora),
            None => ahora,
        };
        *ultimo = Some(turno);
        turno
    };
    let ahora = Instant::now();
    if turno > ahora {
        tokio::time::sleep(turno - ahora).await;
    }
    PETICIONES.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn por_omision_son_ciento_veinte_por_minuto() {
        // 60 000 / 120 = 500 ms entre solicitudes.
        assert_eq!(interpretar(None, None), 500);
    }

    #[test]
    fn el_maximo_por_minuto_se_puede_ajustar() {
        assert_eq!(interpretar(None, Some("60")), 1000);
        assert_eq!(interpretar(None, Some(" 240 ")), 250);
    }

    #[test]
    fn la_pausa_explicita_manda_sobre_el_maximo() {
        assert_eq!(interpretar(Some("75"), Some("120")), 75);
        assert_eq!(interpretar(Some(" 0 "), None), 0);
    }

    #[test]
    fn un_valor_ilegible_usa_el_limite_por_omision() {
        assert_eq!(interpretar(Some("rapido"), Some("cero")), 500);
        assert_eq!(interpretar(None, Some("0")), 500);
    }
}
