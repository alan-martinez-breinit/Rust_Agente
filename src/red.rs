//! Ritmo de las peticiones: un limitador **global** que reparte los turnos de salida para no pasar del máximo que
//! acepta Artus (240 peticiones por minuto en total; ver `PETICIONES_POR_MINUTO`).
//!
//! Antes había una pausa fija de 150 ms antes de cada solicitud. Eso no limitaba nada real: con cuatro lecturas en
//! paralelo se podía pedir 400 veces por minuto y Artus respondía 429 en cadena. Cuando eso pasaba, los reintentos
//! (3 s × intento, hasta 5) dejaban la corrida bloqueada minutos y el criterio terminaba sin nota.
//!
//! Ahora cada solicitud **reserva su turno**: si el turno anterior fue hace menos de `intervalo`, espera hasta que
//! toque. El espaciado se decide al reservar, así que dos lecturas en paralelo no pueden salir a la vez.
//!
//! Hay servidores de Artus que aceptan menos (Huerpel: 120 por minuto). Por eso, tras un 429, el proceso baja a la mitad
//! de su ritmo durante un rato y la petición se repite esperando cada vez más, hasta pasar la ventana de un minuto.
//!
//! `PETICIONES_POR_MINUTO` ajusta el límite (por omisión 240). `PAUSA_ENTRE_PETICIONES_MS` sigue mandando si está
//! puesta: fija el intervalo en milisegundos y se salta el cálculo anterior.
//!
//! **Varios procesos a la vez** (`correr_paralelo.ps1`): si no se fija ninguno de los dos, el límite de 240 por minuto
//! se reparte entre los procesos que están vivos. Cada uno deja una marca en la carpeta temporal del sistema
//! (`rust_agente_limitador`) que renueva cada 5 s; el intervalo es `250 ms × procesos activos`. Así, cuando los cubos
//! chicos terminan, los pesados reciben su parte y la corrida no se queda a 12 por minuto con el resto del cupo sin usar.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Peticiones por minuto de todo el agente (se reparte entre los procesos activos). Se subió de 120 a 240: en la corrida
/// de 10 procesos del 21/12 se sostuvieron ~300 por minuto entre clientes distintos con 5 respuestas 429 en toda la
/// corrida, y un mismo cliente llegó a ~200 por minuto sin ninguna. Con `PETICIONES_POR_MINUTO` se ajusta.
const PETICIONES_POR_MINUTO: u64 = 240;

/// Cuántas veces se intenta una petición que Artus rechaza con 429. Con las esperas de [`espera_tras_429`] son más de
/// dos minutos: alcanza para que se libere la ventana por minuto aunque otras lecturas la estén llenando.
pub const REINTENTOS_POR_429: u32 = 8;

/// Cuánto dura el ritmo reducido después del último 429.
const DURACION_DEL_FRENO: Duration = Duration::from_secs(120);

/// Hasta cuándo se va a la mitad del ritmo.
static FRENADO_HASTA: Mutex<Option<Instant>> = Mutex::new(None);

/// Lo que se espera tras el 429 número `intento` de una petición: 5 s más cada vez, sin pasar de 30.
fn espera_tras_429(intento: u32) -> Duration {
    Duration::from_secs(u64::from(intento.saturating_mul(5).min(30)))
}

/// El intervalo entre peticiones, al doble mientras dure el freno (de 240 por minuto a 120).
fn con_freno(intervalo: Duration, frenado: bool) -> Duration {
    if frenado { intervalo * 2 } else { intervalo }
}

/// Manda una petición y, si Artus responde 429, espera y la repite. `construir` la arma de nuevo en cada intento.
pub async fn enviar_con_reintentos(
    construir: impl Fn() -> reqwest::RequestBuilder,
) -> reqwest::Result<reqwest::Response> {
    let mut intento = 1;
    loop {
        let respuesta = construir().send().await?;
        if respuesta.status() != reqwest::StatusCode::TOO_MANY_REQUESTS || intento >= REINTENTOS_POR_429 {
            return Ok(respuesta);
        }
        esperar_por_429(intento).await;
        intento += 1;
    }
}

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

/// Intervalo entre solicitudes. Con `PAUSA_ENTRE_PETICIONES_MS` o `PETICIONES_POR_MINUTO` puestos es fijo; si no, es el
/// intervalo de todo el cupo multiplicado por los procesos que están corriendo (ver `procesos_activos`).
fn intervalo() -> Duration {
    static FIJO: OnceLock<Option<u64>> = OnceLock::new();
    let fijo = FIJO.get_or_init(|| {
        let pausa = std::env::var("PAUSA_ENTRE_PETICIONES_MS").ok();
        let por_minuto = std::env::var("PETICIONES_POR_MINUTO").ok();
        if pausa.is_none() && por_minuto.is_none() {
            None
        } else {
            Some(interpretar(pausa.as_deref(), por_minuto.as_deref()))
        }
    });
    match fijo {
        Some(milisegundos) => Duration::from_millis(*milisegundos),
        None => Duration::from_millis(interpretar(None, None) * procesos_activos()),
    }
}

/// Carpeta donde cada proceso deja su marca de vida.
fn carpeta_de_marcas() -> std::path::PathBuf {
    std::env::temp_dir().join("rust_agente_limitador")
}

/// Cada cuánto se renueva la marca de este proceso.
const RENUEVA_LA_MARCA: Duration = Duration::from_secs(5);
/// Una marca más vieja que esto es de un proceso que ya terminó (o se cayó).
const VIGENCIA_DE_LA_MARCA: Duration = Duration::from_secs(20);

/// Cuántos procesos del agente están pidiendo a Artus ahora mismo (este incluido, mínimo 1). Se recalcula cada 2 s.
fn procesos_activos() -> u64 {
    static CALCULADO: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    static LATIDO: OnceLock<()> = OnceLock::new();
    LATIDO.get_or_init(|| {
        let marca = carpeta_de_marcas().join(format!("{}.vivo", std::process::id()));
        let _ = std::fs::create_dir_all(carpeta_de_marcas());
        let _ = std::fs::write(&marca, ahora_en_milisegundos().to_string());
        // Hilo aparte: la marca se renueva aunque el proceso esté esperando una respuesta larga.
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(RENUEVA_LA_MARCA);
                let _ = std::fs::write(&marca, ahora_en_milisegundos().to_string());
            }
        });
    });
    let mut guardia = match CALCULADO.lock() {
        Ok(guardia) => guardia,
        Err(envenenado) => envenenado.into_inner(),
    };
    if let Some((cuando, valor)) = *guardia {
        if cuando.elapsed() < Duration::from_secs(2) {
            return valor;
        }
    }
    let valor = contar_marcas_vigentes(&carpeta_de_marcas(), VIGENCIA_DE_LA_MARCA).max(1);
    *guardia = Some((Instant::now(), valor));
    valor
}

/// Milisegundos desde la época Unix.
fn ahora_en_milisegundos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

/// Cuenta las marcas `.vivo` de la carpeta renovadas dentro de `vigencia`. La hora va DENTRO del archivo: en Windows
/// reescribir un archivo con el mismo contenido no siempre mueve su fecha de modificación, y los procesos se contaban
/// como caídos a los 20 s.
fn contar_marcas_vigentes(carpeta: &std::path::Path, vigencia: Duration) -> u64 {
    let Ok(entradas) = std::fs::read_dir(carpeta) else { return 0 };
    let ahora = ahora_en_milisegundos();
    entradas
        .flatten()
        .filter(|entrada| entrada.path().extension().is_some_and(|extension| extension == "vivo"))
        .filter(|entrada| {
            std::fs::read_to_string(entrada.path())
                .ok()
                .and_then(|texto| texto.trim().parse::<u128>().ok())
                .is_some_and(|momento| ahora.saturating_sub(momento) <= vigencia.as_millis())
        })
        .count() as u64
}

/// Quita la marca de este proceso al terminar, para que los demás tomen su parte sin esperar a que caduque.
pub fn liberar_turno() {
    let _ = std::fs::remove_file(carpeta_de_marcas().join(format!("{}.vivo", std::process::id())));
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

/// Tras un 429: espera lo que toca según el intento (sin bloquear el hilo), detiene también a las demás lecturas en
/// paralelo, que si no seguirían golpeando a Artus, y deja el ritmo a la mitad por un rato.
pub async fn esperar_por_429(intento: u32) {
    RECIBIDOS_429.fetch_add(1, Ordering::Relaxed);
    let empezo = Instant::now();
    let hasta = Instant::now() + espera_tras_429(intento);
    if let Ok(mut frenado) = FRENADO_HASTA.lock() {
        *frenado = Some(hasta + DURACION_DEL_FRENO);
    }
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
    let frenado = FRENADO_HASTA.lock().ok().and_then(|hasta| *hasta).is_some_and(|hasta| hasta > Instant::now());
    let intervalo = con_freno(intervalo(), frenado);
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
    fn solo_cuentan_las_marcas_vigentes() {
        let carpeta = std::env::temp_dir().join(format!("prueba_limitador_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&carpeta);
        std::fs::create_dir_all(&carpeta).unwrap();
        let ahora = ahora_en_milisegundos();
        std::fs::write(carpeta.join("1.vivo"), ahora.to_string()).unwrap();
        std::fs::write(carpeta.join("2.vivo"), (ahora - 5_000).to_string()).unwrap();
        // Una marca de hace un minuto es de un proceso que ya no está.
        std::fs::write(carpeta.join("3.vivo"), (ahora - 60_000).to_string()).unwrap();
        std::fs::write(carpeta.join("4.vivo"), "no es una hora").unwrap();
        std::fs::write(carpeta.join("otro.txt"), ahora.to_string()).unwrap();
        assert_eq!(contar_marcas_vigentes(&carpeta, Duration::from_secs(20)), 2);
        assert_eq!(contar_marcas_vigentes(&carpeta, Duration::from_secs(2)), 1);
        assert_eq!(contar_marcas_vigentes(&carpeta.join("no_existe"), Duration::from_secs(20)), 0);
        let _ = std::fs::remove_dir_all(&carpeta);
    }

    #[test]
    fn los_reintentos_por_429_cubren_mas_de_una_ventana_de_un_minuto() {
        let total: Duration = (1..REINTENTOS_POR_429).map(espera_tras_429).sum();
        assert!(total > Duration::from_secs(120), "{total:?}");
        assert_eq!(espera_tras_429(1), Duration::from_secs(5));
        assert_eq!(espera_tras_429(20), Duration::from_secs(30));
    }

    #[test]
    fn tras_un_429_se_va_a_la_mitad_del_ritmo() {
        let normal = Duration::from_millis(250);
        assert_eq!(con_freno(normal, false), normal);
        assert_eq!(con_freno(normal, true), Duration::from_millis(500));
    }

    #[test]
    fn por_omision_son_doscientos_cuarenta_por_minuto() {
        // 60 000 / 240 = 250 ms entre solicitudes.
        assert_eq!(interpretar(None, None), 250);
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
        assert_eq!(interpretar(Some("rapido"), Some("cero")), 250);
        assert_eq!(interpretar(None, Some("0")), 250);
    }
}
