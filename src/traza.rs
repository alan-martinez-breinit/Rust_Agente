//! Traza de tiempos de cada cliente y cubo: en qué paso se va el tiempo y qué trae Artus en cada petición.
//!
//! Por cada «cliente · cubo» se guarda, en orden:
//! - **Pasos**: login con las credenciales del `.env`, catálogo de cubos, esquema del cubo (acceso al cubo), DMS del
//!   backend, cada criterio (lectura de Artus + cálculo) y el cierre (JSON y envío). Cada paso dice cuánto duró y, de ese
//!   tiempo, cuánto fue espera del limitador de peticiones, cuánto respuesta de Artus y cuánto pausa por 429.
//! - **Peticiones**: cada consulta a Artus con sus dimensiones, indicadores, **periodo** (desde/hasta), página, filas que
//!   trajo, si el resultado fue exacto, cuánto esperó su turno y cuánto tardó Artus en responder.
//!
//! Sale por consola (resumen legible) y en `trazas/<cubo>/<CLIENTE>.json` (detalle completo). Al final de cada cubo se
//! imprime el acumulado de todos sus clientes.
//!
//! `TRAZA=0` la apaga por completo; `TRAZA_CONSOLA=0` deja solo los archivos; `TRAZA_PETICIONES=0` quita de la consola la
//! lista de peticiones (siguen en el archivo).
//!
//! Cuando varias lecturas van a la vez (Venta Autos, el reparto de una lectura cortada) los contadores de un paso se
//! mezclan con los de su vecino: la suma de esperas puede pasar de la duración del paso. Para eso está el total del
//! cliente, que siempre es la hora de reloj.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Local;
use serde::Serialize;
use serde_json::Value;

use crate::red::{self, Contadores};

const CARPETA_DE_TRAZAS: &str = "trazas";

#[derive(Debug, Clone, Serialize)]
pub struct PasoRegistrado {
    pub orden: usize,
    pub paso: String,
    pub inicio_ms: u128,
    pub duracion_ms: u128,
    pub peticiones: usize,
    pub espera_limitador_ms: u64,
    pub respuesta_artus_ms: u64,
    pub respuesta_backend_ms: u64,
    pub espera_429_ms: u64,
    pub detalle: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PeticionRegistrada {
    pub n: usize,
    pub inicio_ms: u128,
    /// El paso que estaba abierto cuando salió la petición.
    pub paso: Option<String>,
    pub dimensiones: Vec<String>,
    pub indicadores: Vec<String>,
    pub periodo_desde: String,
    pub periodo_hasta: String,
    pub pagina: u64,
    pub intento: u32,
    /// 0 si no hubo respuesta (error de red).
    pub estado: u16,
    pub filas: Option<usize>,
    pub paginas_totales: Option<u64>,
    pub exacta: Option<bool>,
    pub espera_limitador_ms: u128,
    pub respuesta_artus_ms: u128,
}

/// Una lectura resuelta en la base temporal (SQLite) en lugar de ir a Artus.
#[derive(Debug, Clone, Serialize)]
pub struct ConsultaABase {
    pub n: usize,
    pub inicio_ms: u128,
    pub paso: Option<String>,
    pub dimensiones: Vec<String>,
    pub filas: usize,
    pub duracion_ms: u128,
}

struct Corrida {
    cliente: String,
    cubo: String,
    nombre: String,
    host: Option<String>,
    inicio: Instant,
    hora_de_inicio: String,
    contadores_al_inicio: Contadores,
    pasos: Vec<PasoRegistrado>,
    peticiones: Vec<PeticionRegistrada>,
    consultas_a_base: Vec<ConsultaABase>,
    abiertos: Vec<String>,
}

static CORRIDA: Mutex<Option<Corrida>> = Mutex::new(None);

#[derive(Default)]
struct Acumulado {
    nombre: String,
    clientes: usize,
    con_error: usize,
    total_ms: u128,
    peticiones: usize,
    espera_limitador_ms: u128,
    respuesta_artus_ms: u128,
    espera_429_ms: u128,
    recibidos_429: usize,
    /// paso -> (veces, milisegundos)
    pasos: BTreeMap<String, (usize, u128)>,
}

static ACUMULADO: Mutex<BTreeMap<String, Acumulado>> = Mutex::new(BTreeMap::new());

fn activa() -> bool {
    static VALOR: OnceLock<bool> = OnceLock::new();
    *VALOR.get_or_init(|| !apagado(std::env::var("TRAZA").ok().as_deref()))
}

fn con_consola() -> bool {
    static VALOR: OnceLock<bool> = OnceLock::new();
    *VALOR.get_or_init(|| !apagado(std::env::var("TRAZA_CONSOLA").ok().as_deref()))
}

fn con_lista_de_peticiones() -> bool {
    static VALOR: OnceLock<bool> = OnceLock::new();
    *VALOR.get_or_init(|| !apagado(std::env::var("TRAZA_PETICIONES").ok().as_deref()))
}

fn apagado(valor: Option<&str>) -> bool {
    matches!(valor.map(|texto| texto.trim().to_lowercase()).as_deref(), Some("0" | "no" | "false" | "off"))
}

fn bloqueo<T>(candado: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match candado.lock() {
        Ok(guardia) => guardia,
        Err(envenenado) => envenenado.into_inner(),
    }
}

/// Texto legible de una duración en milisegundos: «350 ms», «4.2 s», «3 min 07 s», «1 h 05 min».
pub fn texto_de_ms(ms: u128) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1_000.0)
    } else if ms < 3_600_000 {
        format!("{} min {:02} s", ms / 60_000, (ms % 60_000) / 1_000)
    } else {
        format!("{} h {:02} min", ms / 3_600_000, (ms % 3_600_000) / 60_000)
    }
}

/// Empieza la traza de un cliente en un cubo. `cubo` es el slug (nombre de la carpeta de salida).
pub fn iniciar(cliente: &str, cubo: &str, nombre: &str) {
    if !activa() {
        return;
    }
    *bloqueo(&CORRIDA) = Some(Corrida {
        cliente: cliente.to_string(),
        cubo: cubo.to_string(),
        nombre: nombre.to_string(),
        host: None,
        inicio: Instant::now(),
        hora_de_inicio: Local::now().format("%H:%M:%S").to_string(),
        contadores_al_inicio: red::contadores(),
        pasos: Vec::new(),
        peticiones: Vec::new(),
        consultas_a_base: Vec::new(),
        abiertos: Vec::new(),
    });
}

/// El servidor de Artus del cliente (solo el host, nunca credenciales).
pub fn fijar_host(host: &str) {
    if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
        corrida.host = Some(host.to_string());
    }
}

/// Un paso ya medido por quien lo hizo (login, catálogo, esquema…).
pub fn registrar_paso(nombre: &str, duracion: Duration, detalle: Option<String>) {
    if !activa() {
        return;
    }
    if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
        let fin = corrida.inicio.elapsed().as_millis();
        let duracion_ms = duracion.as_millis();
        let orden = corrida.pasos.len() + 1;
        corrida.pasos.push(PasoRegistrado {
            orden,
            paso: nombre.to_string(),
            inicio_ms: fin.saturating_sub(duracion_ms),
            duracion_ms,
            peticiones: 0,
            espera_limitador_ms: 0,
            respuesta_artus_ms: 0,
            respuesta_backend_ms: 0,
            espera_429_ms: 0,
            detalle,
        });
    }
}

/// Un paso abierto: al soltarlo (o con `fin`) queda registrado con su duración y sus contadores de red.
pub struct Paso {
    nombre: String,
    detalle: Option<String>,
    desde: Instant,
    contadores: Contadores,
    activo: bool,
}

/// Abre un paso. Se cierra solo al salir del ámbito; `Paso::fin` lo cierra antes.
pub fn paso(nombre: &str) -> Paso {
    let activo = activa();
    if activo {
        if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
            corrida.abiertos.push(nombre.to_string());
        }
    }
    Paso { nombre: nombre.to_string(), detalle: None, desde: Instant::now(), contadores: red::contadores(), activo }
}

impl Paso {
    /// Agrega una nota al paso (cuántas filas, cuántas dimensiones…).
    pub fn detalle(&mut self, texto: impl Into<String>) {
        self.detalle = Some(texto.into());
    }

    pub fn fin(self) {}
}

impl Drop for Paso {
    fn drop(&mut self) {
        if !self.activo {
            return;
        }
        let consumido = red::contadores().desde(&self.contadores);
        let duracion_ms = self.desde.elapsed().as_millis();
        if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
            if let Some(posicion) = corrida.abiertos.iter().rposition(|abierto| *abierto == self.nombre) {
                corrida.abiertos.remove(posicion);
            }
            let fin = corrida.inicio.elapsed().as_millis();
            let orden = corrida.pasos.len() + 1;
            corrida.pasos.push(PasoRegistrado {
                orden,
                paso: self.nombre.clone(),
                inicio_ms: fin.saturating_sub(duracion_ms),
                duracion_ms,
                peticiones: consumido.peticiones,
                espera_limitador_ms: consumido.espera_de_turno_ms,
                respuesta_artus_ms: consumido.respuesta_de_artus_ms,
                respuesta_backend_ms: consumido.respuesta_del_backend_ms,
                espera_429_ms: consumido.espera_por_429_ms,
                detalle: self.detalle.take(),
            });
        }
    }
}

/// Una petición a Artus (`query.php`): su cuerpo, la respuesta si la hubo y cuánto esperó y tardó.
pub fn peticion(
    cuerpo: &Value,
    intento: u32,
    estado: u16,
    respuesta: Option<&Value>,
    espera_del_limitador: Duration,
    tiempo_de_respuesta: Duration,
) {
    red::sumar_respuesta_de_artus(tiempo_de_respuesta);
    if !activa() {
        return;
    }
    let textos = |clave: &str| -> Vec<String> {
        cuerpo
            .get(clave)
            .and_then(Value::as_array)
            .map(|lista| lista.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let periodo = |clave: &str| cuerpo.pointer(&format!("/period/{clave}")).and_then(Value::as_str).unwrap_or("?").to_string();
    let filas = respuesta.and_then(|r| r.pointer("/payload/rows")).and_then(Value::as_array).map(Vec::len);
    let paginas_totales = respuesta.and_then(|r| r.pointer("/payload/infoPagination/totalPages")).and_then(Value::as_u64);
    let exacta = respuesta.and_then(|r| r.pointer("/payload/infoPagination/totalExact")).and_then(Value::as_bool);
    if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
        let fin = corrida.inicio.elapsed().as_millis();
        let n = corrida.peticiones.len() + 1;
        let paso = corrida.abiertos.last().cloned();
        corrida.peticiones.push(PeticionRegistrada {
            n,
            inicio_ms: fin.saturating_sub(tiempo_de_respuesta.as_millis()),
            paso,
            dimensiones: textos("dimensions"),
            indicadores: textos("indicators"),
            periodo_desde: periodo("start"),
            periodo_hasta: periodo("end"),
            pagina: cuerpo.get("currentPage").and_then(Value::as_u64).unwrap_or(1),
            intento,
            estado,
            filas,
            paginas_totales,
            exacta,
            espera_limitador_ms: espera_del_limitador.as_millis(),
            respuesta_artus_ms: tiempo_de_respuesta.as_millis(),
        });
    }
}

/// Una lectura que salió de la base temporal: qué dimensiones se proyectaron, cuántas filas dio y cuánto tardó.
pub fn consulta_a_base(dimensiones: &[&str], filas: usize, duracion: Duration) {
    if !activa() {
        return;
    }
    if let Some(corrida) = bloqueo(&CORRIDA).as_mut() {
        let fin = corrida.inicio.elapsed().as_millis();
        let n = corrida.consultas_a_base.len() + 1;
        let paso = corrida.abiertos.last().cloned();
        corrida.consultas_a_base.push(ConsultaABase {
            n,
            inicio_ms: fin.saturating_sub(duracion.as_millis()),
            paso,
            dimensiones: dimensiones.iter().map(|d| d.to_string()).collect(),
            filas,
            duracion_ms: duracion.as_millis(),
        });
    }
}

/// Una lectura que ya se había hecho a Artus en esta evaluación y se reutilizó sin volver a pedirla. Se anota junto a las
/// consultas a la base temporal, con las dimensiones marcadas como «(ya leída)» y el periodo.
pub fn lectura_repetida(dimensiones: &[&str], desde: chrono::NaiveDate, hasta: chrono::NaiveDate, filas: usize, duracion: Duration) {
    let mut marcadas: Vec<String> = vec![format!("(ya leída {desde}→{hasta})")];
    marcadas.extend(dimensiones.iter().map(|d| d.to_string()));
    let referencias: Vec<&str> = marcadas.iter().map(String::as_str).collect();
    consulta_a_base(&referencias, filas, duracion);
}

/// Cierra la traza del cliente: la imprime, la guarda en `trazas/<cubo>/<CLIENTE>.json` y la suma al acumulado del cubo.
pub fn finalizar(resultado: &Result<(), String>) {
    if !activa() {
        return;
    }
    let Some(corrida) = bloqueo(&CORRIDA).take() else {
        return;
    };
    let total_ms = corrida.inicio.elapsed().as_millis();
    let consumido = red::contadores().desde(&corrida.contadores_al_inicio);
    let hora_de_fin = Local::now().format("%H:%M:%S").to_string();

    let suma_de = |nombre: &str| -> u128 {
        corrida.pasos.iter().filter(|p| p.paso.starts_with(nombre)).map(|p| p.duracion_ms).sum()
    };
    let login_ms = suma_de("Login");
    let catalogo_ms = suma_de("Catálogo");
    let esquema_ms = suma_de("Acceso al cubo");
    let red_ms = u128::from(consumido.espera_de_turno_ms)
        + u128::from(consumido.respuesta_de_artus_ms)
        + u128::from(consumido.respuesta_del_backend_ms)
        + u128::from(consumido.espera_por_429_ms);
    let resto_ms = total_ms.saturating_sub(login_ms + catalogo_ms + esquema_ms + red_ms);

    if con_consola() {
        imprimir(&corrida, &hora_de_fin, total_ms, &consumido, resultado, resto_ms);
    }

    // Acumulado del cubo.
    {
        let mut acumulado = bloqueo(&ACUMULADO);
        let del_cubo = acumulado.entry(corrida.cubo.clone()).or_default();
        del_cubo.nombre = corrida.nombre.clone();
        del_cubo.clientes += 1;
        if resultado.is_err() {
            del_cubo.con_error += 1;
        }
        del_cubo.total_ms += total_ms;
        del_cubo.peticiones += consumido.peticiones;
        del_cubo.espera_limitador_ms += u128::from(consumido.espera_de_turno_ms);
        del_cubo.respuesta_artus_ms += u128::from(consumido.respuesta_de_artus_ms);
        del_cubo.espera_429_ms += u128::from(consumido.espera_por_429_ms);
        del_cubo.recibidos_429 += consumido.recibidos_429;
        for paso in &corrida.pasos {
            let entrada = del_cubo.pasos.entry(paso.paso.clone()).or_insert((0, 0));
            entrada.0 += 1;
            entrada.1 += paso.duracion_ms;
        }
    }

    if let Err(error) = guardar(&corrida, &hora_de_fin, total_ms, &consumido, resultado, resto_ms) {
        println!("  Traza: no se pudo guardar el archivo: {error}");
    }
}

fn imprimir(
    corrida: &Corrida,
    hora_de_fin: &str,
    total_ms: u128,
    consumido: &Contadores,
    resultado: &Result<(), String>,
    resto_ms: u128,
) {
    println!(
        "  --- TRAZA {} · {} · {} → {} · total {} ---",
        corrida.cliente,
        corrida.nombre,
        corrida.hora_de_inicio,
        hora_de_fin,
        texto_de_ms(total_ms)
    );
    if let Some(host) = &corrida.host {
        println!("  Servidor de Artus: {host}");
    }
    println!("  {:>3}  {:>9}  {:>9}  {:>4}  {:>9}  {:>9}  {:>9}  paso", "#", "inicia", "dura", "req", "limitador", "Artus", "backend");
    let mut pasos: Vec<&PasoRegistrado> = corrida.pasos.iter().collect();
    pasos.sort_by_key(|p| (p.inicio_ms, p.orden));
    for p in pasos {
        let detalle = p.detalle.as_deref().map(|d| format!(" · {d}")).unwrap_or_default();
        let en_red = |ms: u64| if p.peticiones == 0 && ms == 0 { "—".to_string() } else { texto_de_ms(u128::from(ms)) };
        println!(
            "  {:>3}  {:>9}  {:>9}  {:>4}  {:>9}  {:>9}  {:>9}  {}{}",
            p.orden,
            format!("+{}", texto_de_ms(p.inicio_ms)),
            texto_de_ms(p.duracion_ms),
            p.peticiones,
            en_red(p.espera_limitador_ms),
            en_red(p.respuesta_artus_ms),
            en_red(p.respuesta_backend_ms),
            p.paso,
            detalle
        );
    }
    println!(
        "  Red: {} peticiones · esperando turno del limitador {} · respondiendo Artus {} · respondiendo el backend DCA {} · pausas por 429 {} ({} recibidos) · resto (cálculo, disco, otros) {}",
        consumido.peticiones,
        texto_de_ms(u128::from(consumido.espera_de_turno_ms)),
        texto_de_ms(u128::from(consumido.respuesta_de_artus_ms)),
        texto_de_ms(u128::from(consumido.respuesta_del_backend_ms)),
        texto_de_ms(u128::from(consumido.espera_por_429_ms)),
        consumido.recibidos_429,
        texto_de_ms(resto_ms)
    );
    if let Err(error) = resultado {
        println!("  Terminó con error: {error}");
    }
    if !corrida.consultas_a_base.is_empty() {
        let suma: u128 = corrida.consultas_a_base.iter().map(|c| c.duracion_ms).sum();
        println!(
            "  BD temporal (SQLite): {} lecturas resueltas sin ir a Artus · {} en total",
            corrida.consultas_a_base.len(),
            texto_de_ms(suma)
        );
        if con_lista_de_peticiones() {
            for c in &corrida.consultas_a_base {
                println!(
                    "    b{:<3} dims [{}] · {} filas · {}",
                    c.n,
                    c.dimensiones.join(", "),
                    c.filas,
                    texto_de_ms(c.duracion_ms)
                );
            }
        }
    }
    if con_lista_de_peticiones() && !corrida.peticiones.is_empty() {
        println!("  Lo que trajo Artus (periodo = lo que se pidió en period.start → period.end):");
        for q in &corrida.peticiones {
            let paginas = match (q.paginas_totales, q.filas) {
                (Some(total), Some(_)) => format!("pág {}/{}", q.pagina, total),
                _ => format!("pág {}", q.pagina),
            };
            let filas = q.filas.map(|f| format!("{f} filas")).unwrap_or_else(|| "sin respuesta".to_string());
            let exacta = match q.exacta {
                Some(true) => "exacta",
                Some(false) => "CORTADA",
                None => "",
            };
            let reintento = if q.intento > 1 { format!(" · intento {}", q.intento) } else { String::new() };
            let estado = if q.estado == 200 || q.estado == 0 { String::new() } else { format!(" · HTTP {}", q.estado) };
            println!(
                "    p{:<3} dims [{}] · ind [{}] · {} → {} · {} · {} {}{}{} · turno {} · Artus {}",
                q.n,
                q.dimensiones.join(", "),
                q.indicadores.join(", "),
                q.periodo_desde,
                q.periodo_hasta,
                paginas,
                filas,
                exacta,
                reintento,
                estado,
                texto_de_ms(q.espera_limitador_ms),
                texto_de_ms(q.respuesta_artus_ms)
            );
        }
    }
}

fn guardar(
    corrida: &Corrida,
    hora_de_fin: &str,
    total_ms: u128,
    consumido: &Contadores,
    resultado: &Result<(), String>,
    resto_ms: u128,
) -> Result<(), String> {
    let carpeta: PathBuf = [CARPETA_DE_TRAZAS, corrida.cubo.as_str()].iter().collect();
    fs::create_dir_all(&carpeta).map_err(|e| format!("no se pudo crear '{}': {e}", carpeta.display()))?;
    let ruta = carpeta.join(format!("{}.json", corrida.cliente));
    let contenido = serde_json::json!({
        "cliente": corrida.cliente,
        "cubo": corrida.nombre,
        "servidor_artus": corrida.host,
        "hora_de_inicio": corrida.hora_de_inicio,
        "hora_de_fin": hora_de_fin,
        "total_ms": total_ms,
        "total": texto_de_ms(total_ms),
        "resultado": match resultado { Ok(()) => "ok".to_string(), Err(e) => format!("error: {e}") },
        "red": {
            "peticiones": consumido.peticiones,
            "espera_turno_limitador_ms": consumido.espera_de_turno_ms,
            "respuesta_artus_ms": consumido.respuesta_de_artus_ms,
            "respuesta_backend_dca_ms": consumido.respuesta_del_backend_ms,
            "pausas_por_429_ms": consumido.espera_por_429_ms,
            "recibidos_429": consumido.recibidos_429,
            "resto_calculo_y_otros_ms": resto_ms,
        },
        "pasos": corrida.pasos,
        "peticiones": corrida.peticiones,
        "consultas_a_la_bd_temporal": corrida.consultas_a_base,
    });
    let texto = serde_json::to_string_pretty(&contenido).map_err(|e| format!("no se pudo serializar: {e}"))?;
    fs::write(&ruta, texto).map_err(|e| format!("no se pudo escribir '{}': {e}", ruta.display()))
}

/// Resumen de todos los clientes de un cubo: dónde se fue el tiempo en conjunto.
pub fn resumen_del_cubo(cubo: &str) {
    if !activa() || !con_consola() {
        return;
    }
    let acumulado = bloqueo(&ACUMULADO);
    let Some(a) = acumulado.get(cubo) else {
        return;
    };
    let porcentaje = |parte: u128| if a.total_ms == 0 { 0.0 } else { parte as f64 * 100.0 / a.total_ms as f64 };
    println!("  --- TRAZA DEL CUBO {} · {} clientes ({} con error) ---", a.nombre, a.clientes, a.con_error);
    println!(
        "  Suma de tiempos de los clientes: {} · {} peticiones ({:.1} por cliente)",
        texto_de_ms(a.total_ms),
        a.peticiones,
        if a.clientes == 0 { 0.0 } else { a.peticiones as f64 / a.clientes as f64 }
    );
    println!(
        "  Esperando turno del limitador: {} ({:.0} %) · Artus respondiendo: {} ({:.0} %) · pausas por 429: {} ({:.0} %, {} recibidos)",
        texto_de_ms(a.espera_limitador_ms),
        porcentaje(a.espera_limitador_ms),
        texto_de_ms(a.respuesta_artus_ms),
        porcentaje(a.respuesta_artus_ms),
        texto_de_ms(a.espera_429_ms),
        porcentaje(a.espera_429_ms),
        a.recibidos_429
    );
    let mut pasos: Vec<(&String, &(usize, u128))> = a.pasos.iter().collect();
    pasos.sort_by_key(|(_, (_, ms))| std::cmp::Reverse(*ms));
    for (nombre, (veces, ms)) in pasos {
        println!(
            "    {:<58} {:>4}×  {:>10} en total · {:>10} por vez",
            nombre,
            veces,
            texto_de_ms(*ms),
            texto_de_ms(*ms / (*veces).max(1) as u128)
        );
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_tiempo_se_escribe_en_la_unidad_que_toca() {
        assert_eq!(texto_de_ms(350), "350 ms");
        assert_eq!(texto_de_ms(4_200), "4.2 s");
        assert_eq!(texto_de_ms(187_000), "3 min 07 s");
        assert_eq!(texto_de_ms(3_900_000), "1 h 05 min");
    }

    #[test]
    fn solo_los_valores_de_apagado_la_apagan() {
        assert!(apagado(Some("0")));
        assert!(apagado(Some(" Off ")));
        assert!(!apagado(Some("1")));
        assert!(!apagado(None));
    }

    #[test]
    fn la_peticion_guarda_dimensiones_periodo_y_filas() {
        let cuerpo = serde_json::json!({
            "dimensions": ["servidor", "fec-finop"],
            "indicators": ["unidades"],
            "period": { "key": 1, "start": "2025-12-18", "end": "2026-12-19" },
            "currentPage": 2,
        });
        let respuesta = serde_json::json!({
            "payload": { "rows": [[1], [2], [3]], "infoPagination": { "totalPages": 3, "totalExact": true } }
        });
        iniciar("PRUEBA", "prueba-traza", "Prueba");
        peticion(&cuerpo, 1, 200, Some(&respuesta), Duration::from_millis(500), Duration::from_millis(120));
        let corrida = bloqueo(&CORRIDA).take().expect("hay corrida");
        // Si otra prueba la apagó con TRAZA=0 no hay nada que revisar.
        let q = &corrida.peticiones[0];
        assert_eq!(q.dimensiones, vec!["servidor", "fec-finop"]);
        assert_eq!(q.periodo_desde, "2025-12-18");
        assert_eq!(q.periodo_hasta, "2026-12-19");
        assert_eq!((q.pagina, q.filas, q.paginas_totales, q.exacta), (2, Some(3), Some(3), Some(true)));
        assert_eq!((q.espera_limitador_ms, q.respuesta_artus_ms), (500, 120));
    }
}
