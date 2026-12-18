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

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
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

/// Milisegundos que las peticiones esperaron su turno en el limitador (suma de todas las lecturas en vuelo).
static ESPERA_DE_TURNO_MS: AtomicU64 = AtomicU64::new(0);
/// Milisegundos detenidos por un 429 (la pausa del reintento y la detención general que impone a las demás lecturas).
static ESPERA_POR_429_MS: AtomicU64 = AtomicU64::new(0);
/// Cuántos 429 se han recibido.
static RECIBIDOS_429: AtomicUsize = AtomicUsize::new(0);
/// Milisegundos que Artus tardó en responder (desde el envío hasta tener el cuerpo leído), sumados.
static RESPUESTA_DE_ARTUS_MS: AtomicU64 = AtomicU64::new(0);
/// Lo mismo para el backend DCA (cuentas, DMS de los servidores, monitor de cargas).
static RESPUESTA_DEL_BACKEND_MS: AtomicU64 = AtomicU64::new(0);

/// Foto de los contadores de red; la resta de dos fotos dice qué costó un tramo de la corrida.
#[derive(Debug, Clone, Copy, Default)]
pub struct Contadores {
    pub peticiones: usize,
    pub espera_de_turno_ms: u64,
    pub espera_por_429_ms: u64,
    pub recibidos_429: usize,
    pub respuesta_de_artus_ms: u64,
    pub respuesta_del_backend_ms: u64,
}

impl Contadores {
    /// Lo que pasó entre `antes` y `self`.
    pub fn desde(&self, antes: &Contadores) -> Contadores {
        Contadores {
            peticiones: self.peticiones.saturating_sub(antes.peticiones),
            espera_de_turno_ms: self.espera_de_turno_ms.saturating_sub(antes.espera_de_turno_ms),
            espera_por_429_ms: self.espera_por_429_ms.saturating_sub(antes.espera_por_429_ms),
            recibidos_429: self.recibidos_429.saturating_sub(antes.recibidos_429),
            respuesta_de_artus_ms: self.respuesta_de_artus_ms.saturating_sub(antes.respuesta_de_artus_ms),
            respuesta_del_backend_ms: self.respuesta_del_backend_ms.saturating_sub(antes.respuesta_del_backend_ms),
        }
    }
}

pub fn contadores() -> Contadores {
    Contadores {
        peticiones: PETICIONES.load(Ordering::Relaxed),
        espera_de_turno_ms: ESPERA_DE_TURNO_MS.load(Ordering::Relaxed),
        espera_por_429_ms: ESPERA_POR_429_MS.load(Ordering::Relaxed),
        recibidos_429: RECIBIDOS_429.load(Ordering::Relaxed),
        respuesta_de_artus_ms: RESPUESTA_DE_ARTUS_MS.load(Ordering::Relaxed),
        respuesta_del_backend_ms: RESPUESTA_DEL_BACKEND_MS.load(Ordering::Relaxed),
    }
}

/// Suma lo que el backend DCA tardó en responder una petición.
pub fn sumar_respuesta_del_backend(duracion: Duration) {
    RESPUESTA_DEL_BACKEND_MS.fetch_add(duracion.as_millis() as u64, Ordering::Relaxed);
}

/// Suma lo que Artus tardó en responder una petición.
pub fn sumar_respuesta_de_artus(duracion: Duration) {
    RESPUESTA_DE_ARTUS_MS.fetch_add(duracion.as_millis() as u64, Ordering::Relaxed);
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
    RECIBIDOS_429.fetch_add(1, Ordering::Relaxed);
    let empezo = Instant::now();
    let hasta = Instant::now() + Duration::from_secs(u64::from(3 * intento));
    if let Ok(mut detenidas) = DETENIDAS_HASTA.lock() {
        if detenidas.is_none_or(|actual| actual < hasta) {
            *detenidas = Some(hasta);
        }
    }
    tokio::time::sleep_until(tokio::time::Instant::from_std(hasta)).await;
    ESPERA_POR_429_MS.fetch_add(empezo.elapsed().as_millis() as u64, Ordering::Relaxed);
}

/// Si otra lectura recibió un 429, espera a que termine la detención.
async fn esperar_si_hay_detencion() {
    let hasta = DETENIDAS_HASTA.lock().ok().and_then(|detenidas| *detenidas);
    if let Some(hasta) = hasta {
        if hasta > Instant::now() {
            let empezo = Instant::now();
            tokio::time::sleep_until(tokio::time::Instant::from_std(hasta)).await;
            ESPERA_POR_429_MS.fetch_add(empezo.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
    }
}

/// Reserva el siguiente turno y espera a que toque. Es el único punto de entrada: toda solicitud de lectura pasa
/// por aquí, así que el límite se cumple aunque las lecturas corran juntas. Devuelve cuánto esperó en total.
pub async fn pausa() -> Duration {
    let empezo = Instant::now();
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
        let espera = turno - ahora;
        tokio::time::sleep(espera).await;
        ESPERA_DE_TURNO_MS.fetch_add(espera.as_millis() as u64, Ordering::Relaxed);
    }
    PETICIONES.fetch_add(1, Ordering::Relaxed);
    empezo.elapsed()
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
