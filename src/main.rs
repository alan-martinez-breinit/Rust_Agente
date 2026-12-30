// Varios cubos comparten módulos (`formato_datos`, `informacion_actualizada`, …) de los que solo usan una parte; el
// código "sin usar" es API de esos módulos, no un descuido.
#![allow(dead_code)]

mod almacen_temporal;
mod artus;
mod base_ancha;
mod auth;
mod backend;
mod cache;
mod calendario;
mod redaccion;
mod cxc;
mod explicacion;
mod finanzas;
mod informacion_fin_op;
mod inventario_autos;
mod inventario_refacciones;
mod lealtad_predictivo;
mod lectura;
mod objetivo_autos;
mod objetivo_servicios;
mod red;
mod salida;
mod traza;
mod venta_autos;
mod venta_servicio_refacciones;
mod venta_vs_inventario;

use std::collections::{BTreeMap, BTreeSet};
use std::env;

use chrono::{Days, NaiveDate};
use dotenvy::dotenv;
use reqwest::Client;

use artus::NOMBRE_DEL_CUBO;
use auth::Credenciales;
use backend::SesionDelBackend;
use backend::cargas_de_noche::{ProgramacionDeCarga, programacion_de_los_servidores};
use backend::resolucion_de_cuenta::resolver_cuenta_del_backend;
use salida::{CriterioDelArchivo, Nota};
use venta_autos::homologacion;
use venta_autos::informacion_actualizada::{
    ServidorObservado, SinInformacion, informacion_actualizada_con_sin_informacion,
};

use almacen_temporal::{AlmacenTemporal, DatasetFilas};

fn con_tiempo(mut criterio: CriterioDelArchivo, ms: u128) -> CriterioDelArchivo {
    traza::registrar_paso(
        &format!("Criterio {} · evaluación", criterio.criterio),
        std::time::Duration::from_millis(ms.min(u64::MAX as u128) as u64),
        None,
    );
    criterio.tiempo_ms = Some(ms);
    criterio.tiempo_de_evaluacion = Some(salida::formato_de_tiempo(std::time::Duration::from_millis(ms.min(u64::MAX as u128) as u64)));
    criterio
}


/// Agente de usuario de navegador: algunos servidores rechazan peticiones sin él.
const AGENTE_DE_USUARIO: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Vigencia del caché del DMS por servidor: casi no cambia.
const VIGENCIA_DE_DMS: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

#[tokio::main]
async fn main() {
    dotenv().ok();

    // Sin tiempo límite una conexión que se cae deja el proceso esperando para siempre (el 21/12 una corrida perdió horas
    // así). Con esto la petición falla y `pedir` la reintenta.
    let http = Client::builder()
        .user_agent(AGENTE_DE_USUARIO)
        .connect_timeout(std::time::Duration::from_secs(20))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .expect("no se pudo construir el cliente HTTP");

    let mut clientes = seleccionar_clientes(auth::credenciales_desde_el_entorno());
    // Orden alfabético por identificador (ACASA, ADC, AUTOPOLIS…).
    clientes.sort_by_key(|cliente| cliente.identificador.to_uppercase());
    if clientes.is_empty() {
        eprintln!("No hay clientes CLIENTE_* completos en el .env (ni coinciden con SOLO_CLIENTES).");
        std::process::exit(1);
    }

    let backend = match SesionDelBackend::abrir(&http).await {
        Ok(sesion) => {
            println!("Backend DCA: inicio de sesión correcto ({} cuentas).", sesion.cuentas.len());
            Some(sesion)
        }
        Err(error) => {
            println!("Backend DCA: {error}. Los DMS quedarán sin identificar.");
            None
        }
    };

    let hoy = calendario::hoy_en_mexico();
    let fecha_esperada = calendario::dia_habil_anterior(hoy);
    println!("Hoy: {hoy} · día hábil anterior (esperado): {fecha_esperada}");
    let cubos = cubos_a_evaluar();
    println!("Cubos a evaluar: {}\n", cubos.iter().cloned().collect::<Vec<_>>().join(", "));

    if !evaluar_prefijos_activo() {
        println!("Prefijos en claves: apagados (EVALUAR_PREFIJOS=1 los enciende).");
    }

    // Cubo por cubo, en el orden de `ORDEN_DE_CUBOS`; dentro de cada cubo, los clientes en orden alfabético. Así ACASA
    // termina el cubo 1, sigue ADC con el cubo 1 y así hasta el último cliente; después empieza el cubo 2 con ACASA.
    let inicio_total = std::time::Instant::now();
    let peticiones_totales_antes = red::peticiones();
    let mut resumen: Vec<(String, std::time::Duration, usize)> = Vec::new();
    for cubo in ORDEN_DE_CUBOS {
        if !cubos.contains(cubo) {
            continue;
        }
        println!("######## {} ########", nombre_del_cubo_para_pantalla(cubo));
        let inicio_del_cubo = std::time::Instant::now();
        let peticiones_del_cubo_antes = red::peticiones();
        for cliente in &clientes {
            println!("== {} · {} ==", cliente.identificador, nombre_del_cubo_para_pantalla(cubo));
            let inicio_del_cliente = std::time::Instant::now();
            lectura::reiniciar_lecturas_hechas();
            traza::iniciar(&cliente.identificador, cubo, nombre_del_cubo_para_pantalla(cubo));
            let resultado = evaluar_un_cubo(cubo, &http, backend.as_ref(), cliente, hoy, fecha_esperada).await;
            traza::finalizar(&resultado);
            println!("  Tiempo ({} · {}): {}", cliente.identificador, nombre_del_cubo_para_pantalla(cubo), salida::formato_de_tiempo(inicio_del_cliente.elapsed()));
            println!();
        }
        let duracion = inicio_del_cubo.elapsed();
        let peticiones = red::peticiones().saturating_sub(peticiones_del_cubo_antes);
        println!(
            "######## {} · {} clientes · {} peticiones · {} ########\n",
            nombre_del_cubo_para_pantalla(cubo),
            clientes.len(),
            peticiones,
            salida::formato_de_tiempo(duracion)
        );
        traza::resumen_del_cubo(cubo);
        println!();
        resumen.push((nombre_del_cubo_para_pantalla(cubo).to_string(), duracion, peticiones));
    }

    // Los demás procesos en paralelo toman su parte del cupo de Artus desde ya.
    red::liberar_turno();
    println!("==================== RESUMEN DE TIEMPOS ====================");
    for (nombre, duracion, peticiones) in &resumen {
        println!("  {nombre:<32} {:<22} {peticiones} peticiones", salida::formato_de_tiempo(*duracion));
    }
    println!(
        "  {:<32} {:<22} {} peticiones ({} clientes, {} cubos)",
        "TOTAL",
        salida::formato_de_tiempo(inicio_total.elapsed()),
        red::peticiones().saturating_sub(peticiones_totales_antes),
        clientes.len(),
        resumen.len()
    );
}

/// Los criterios de «Prefijos en claves» están apagados: el código sigue ahí, pero no se leen datos ni se evalúan ni se
/// mandan. `EVALUAR_PREFIJOS=1` los vuelve a encender.
fn evaluar_prefijos_activo() -> bool {
    matches!(
        env::var("EVALUAR_PREFIJOS").ok().map(|texto| texto.trim().to_lowercase()).as_deref(),
        Some("1" | "si" | "sí" | "true" | "yes")
    )
}

/// Evalúa un cubo de un cliente; un error se imprime y no detiene la corrida.
async fn evaluar_un_cubo(
    cubo: &str,
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let resultado = match cubo {
        CUBO_OBJETIVO_AUTOS => evaluar_objetivo_autos(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_OBJETIVO_SERVICIO => evaluar_objetivo_servicio(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_INVENTARIO_AUTOS => evaluar_inventario_autos(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_INVENTARIO_REFACCIONES => evaluar_inventario_refacciones(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_VENTA_AUTOS => evaluar_cliente(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_CXC => evaluar_cxc(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_VENTA_VS_INVENTARIO => evaluar_venta_vs_inventario(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_LEALTAD_PREDICTIVO => evaluar_lealtad_predictivo(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_VENTA_SERVICIO => evaluar_servicio_y_refacciones(http, backend, cliente, hoy, fecha_esperada).await,
        CUBO_FINANZAS => evaluar_finanzas(http, backend, cliente, hoy, fecha_esperada).await,
        otro => Err(format!("cubo desconocido: {otro}")),
    };
    if let Err(error) = &resultado {
        println!("  ERROR ({}): {error}", nombre_del_cubo_para_pantalla(cubo));
    }
    resultado
}

/// El orden en que corren los cubos con `cargo run`.
const ORDEN_DE_CUBOS: [&str; 10] = [
    CUBO_OBJETIVO_AUTOS,
    CUBO_OBJETIVO_SERVICIO,
    CUBO_INVENTARIO_AUTOS,
    CUBO_INVENTARIO_REFACCIONES,
    CUBO_VENTA_AUTOS,
    CUBO_CXC,
    CUBO_VENTA_VS_INVENTARIO,
    CUBO_LEALTAD_PREDICTIVO,
    CUBO_VENTA_SERVICIO,
    CUBO_FINANZAS,
];

fn nombre_del_cubo_para_pantalla(cubo: &str) -> &str {
    match cubo {
        CUBO_OBJETIVO_AUTOS => "Objetivos Autos",
        CUBO_OBJETIVO_SERVICIO => "Objetivos Servicio",
        CUBO_INVENTARIO_AUTOS => "Inventario Autos",
        CUBO_INVENTARIO_REFACCIONES => "Inventario Refacciones",
        CUBO_VENTA_AUTOS => "Venta Autos",
        CUBO_CXC => "CxC",
        CUBO_VENTA_VS_INVENTARIO => "Venta vs inventario",
        CUBO_LEALTAD_PREDICTIVO => "Lealtad Predictivo",
        CUBO_VENTA_SERVICIO => "Venta Servicio y Refacciones",
        CUBO_FINANZAS => "Finanzas",
        otro => otro,
    }
}

const CUBO_VENTA_AUTOS: &str = "venta-autos";
const CUBO_VENTA_SERVICIO: &str = "venta-servicio";
const CUBO_INVENTARIO_AUTOS: &str = "inventario-autos";
const CUBO_INVENTARIO_REFACCIONES: &str = "inventario-refacciones";
const CUBO_OBJETIVO_AUTOS: &str = "objetivos-autos";
const CUBO_OBJETIVO_SERVICIO: &str = "objetivos-servicio";
const CUBO_LEALTAD_PREDICTIVO: &str = "lealtad-predictivo";
const CUBO_CXC: &str = "cxc";
const CUBO_VENTA_VS_INVENTARIO: &str = "venta-vs-inventario";
const CUBO_FINANZAS: &str = "finanzas";

/// `CUBOS=inventario-autos` (o `CUBOS=venta-autos,inventario-refacciones`, o `CUBOS=todos`) elige qué cubos se evalúan. Sin la
/// variable corren todos, en el orden de `ORDEN_DE_CUBOS`.
fn cubos_a_evaluar() -> BTreeSet<String> {
    let conocidos = [
        CUBO_VENTA_AUTOS,
        CUBO_VENTA_SERVICIO,
        CUBO_INVENTARIO_AUTOS,
        CUBO_INVENTARIO_REFACCIONES,
        CUBO_OBJETIVO_AUTOS,
        CUBO_OBJETIVO_SERVICIO,
        CUBO_LEALTAD_PREDICTIVO,
        CUBO_CXC,
        CUBO_VENTA_VS_INVENTARIO,
        CUBO_FINANZAS,
    ];
    let pedidos: BTreeSet<String> = env::var("CUBOS")
        .unwrap_or_default()
        .split(',')
        .map(|cubo| cubo.trim().to_lowercase())
        .filter(|cubo| !cubo.is_empty())
        .collect();
    if pedidos.is_empty() {
        return conocidos.iter().map(|cubo| cubo.to_string()).collect();
    }
    if !pedidos.contains("todos") {
        println!("Aviso: CUBOS={} está puesto en esta terminal; solo corre esos cubos. Para correr todos, borra la variable (Remove-Item Env:CUBOS) o abre una terminal nueva.", env::var("CUBOS").unwrap_or_default());
    }
    if pedidos.contains("todos") {
        return conocidos.iter().map(|cubo| cubo.to_string()).collect();
    }
    for cubo in &pedidos {
        if !conocidos.contains(&cubo.as_str()) {
            println!("Aviso: CUBOS trae «{cubo}», que no se conoce. Los cubos son: {}, o «todos».", conocidos.join(", "));
        }
    }
    pedidos
}

/// `SOLO_CLIENTES=CONTINENTAL,ACASA` limita la corrida a esos clientes (pruebas).
fn seleccionar_clientes(todos: Vec<Credenciales>) -> Vec<Credenciales> {
    let Ok(lista) = env::var("SOLO_CLIENTES") else {
        return todos;
    };
    println!("Aviso: SOLO_CLIENTES={lista} está puesto en esta terminal; solo corre esos clientes. Para correr todos, borra la variable (Remove-Item Env:SOLO_CLIENTES) o abre una terminal nueva.");
    let pedidos: Vec<String> = lista
        .split(',')
        .map(|id| id.trim().to_uppercase())
        .filter(|id| !id.is_empty())
        .collect();
    todos
        .into_iter()
        .filter(|cliente| pedidos.contains(&cliente.identificador.to_uppercase()))
        .collect()
}


async fn evaluar_cliente(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio_de_la_evaluacion = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let peticiones_al_inicio = red::peticiones();
    let token = cliente.iniciar_sesion(http).await?;
    println!("  Sesión iniciada.");

    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    println!("  Cubos ({}):", cubos.len());
    for cubo in &cubos {
        println!("    - {} (clave {}, slug {})", cubo.nombre, cubo.clave, cubo.slug);
    }

    if !cubos.iter().any(|cubo| cubo.nombre == NOMBRE_DEL_CUBO) {
        println!("  No tiene el cubo \"Venta Autos\"; no hay nada que evaluar.");
        return Ok(());
    }

    let Some(esquema) = artus::esquema_venta_autos(http, &cliente.direccion_api, &token).await?
    else {
        return Err("el catálogo trae \"Venta Autos\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    for requerido in [artus::DIMENSION_DEL_DIA, artus::INDICADOR_DE_UNIDADES] {
        let existe = esquema.dimensiones.iter().any(|d| d == requerido)
            || esquema.indicadores.iter().any(|i| i == requerido);
        if !existe {
            return Err(format!("al cubo le falta \"{requerido}\""));
        }
    }

    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    let dimensiones_con_nombre: Vec<String> = esquema
        .nombres_de_dimensiones
        .iter()
        .map(|(slug, nombre)| format!("{slug} ({nombre})"))
        .collect();
    println!("  Dimensiones del cubo: {}", dimensiones_con_nombre.join(", "));

    // ===== BD temporal: se extrae toda la info una vez y se guarda aquí =====
    let almacen = AlmacenTemporal::crear(&cliente.identificador, "VentaAutos")?;
    almacen.guardar_meta("cliente", &cliente.identificador)?;
    almacen.guardar_meta("cubo", "Venta Autos")?;
    println!("  BD temporal: {}", almacen.ruta().display());

    let t_extraccion = std::time::Instant::now();

    // Criterio 1: información actualizada (ventana de revisión).
    let desde_actualizada = calendario::inicio_de_la_revision(hoy);
    let hasta_actualizada = hoy + Days::new(1);
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    // Extraer en paralelo: actualizada + DMS + 6 datasets de criterios (reduce tiempo de pared)
    let por_servidor_fut = artus::dias_por_servidor(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        &dimension,
        desde_actualizada,
        hasta_actualizada,
    );
    let dms_de_fut = dms_de_cada_servidor(http, backend, &cliente.identificador);
    // Homologación y nulos leen cada columna por su POSICIÓN (servidor, dimensiones, contexto, unidades): se piden
    // todas y en el orden de sus constantes. Antes se descartaban las que no estaban con ese nombre exacto en el
    // esquema («companias» en un cubo que la llama «razon-social», «nuevousado» en uno que usa «nuevo-usado»), y cada
    // columna siguiente se corría un lugar: Nuevo/usado salía con VINs o con «DEMO» y el contexto con versiones.
    // Si el cubo no trae una dimensión con ningún nombre, el criterio queda sin evaluar y el mensaje la nombra.
    let slugs_h_ref: Vec<&str> = std::iter::once(dimension.as_str())
        .chain(homologacion::DIMENSIONES.iter().chain(homologacion::CONTEXTO.iter()).map(|(slug, _)| *slug))
        .collect();
    let slugs_n_ref: Vec<&str> = std::iter::once(dimension.as_str())
        .chain(
            venta_autos::nulls_na_vacios::DIMENSIONES
                .iter()
                .chain(venta_autos::nulls_na_vacios::CONTEXTO.iter())
                .map(|(slug, _)| *slug),
        )
        .collect();
    let faltan_h = artus::dimensiones_que_faltan(&slugs_h_ref, &esquema.dimensiones);
    let faltan_n = artus::dimensiones_que_faltan(&slugs_n_ref, &esquema.dimensiones);

    let formato_prefijos = venta_autos::prefijos_claves::formato_de_cliente(&cliente.identificador);
    let prefijos_activos = evaluar_prefijos_activo();

    use venta_autos::formato_datos::{Campo as CampoFormatoDato, datos as datos_formato};
    let campos_fecha: Vec<CampoFormatoDato> = esquema
        .nombres_de_dimensiones
        .iter()
        .filter(|(slug, _)| slug != &dimension)
        .map(|(slug, nombre)| CampoFormatoDato { slug: slug.clone(), nombre: nombre.clone() })
        .filter(|campo| venta_autos::formato_datos::es_campo_de_fecha(campo))
        .collect();

    // ===== Una sola extracción ancha: se consulta Artus una vez y todo se guarda en la BD temporal =====
    // Los criterios piden sus dimensiones y salen de aquí (con GROUP BY) sin volver a Artus. Si la extracción falla,
    // cada criterio consulta a Artus por su cuenta, como antes.
    lectura::desactivar_base();
    {
        let mut ancha: Vec<String> = Vec::new();
        let mut agregar = |slug: &str| {
            let en_cubo = artus::slug_en_cubo(slug);
            if esquema.dimensiones.contains(&en_cubo) && !ancha.contains(&en_cubo) {
                ancha.push(en_cubo);
            }
        };
        agregar(&dimension);
        for s in slugs_h_ref.iter().chain(slugs_n_ref.iter()) {
            agregar(s);
        }
        for s in venta_autos::informacion_duplicada::datos::dimensiones(&dimension).iter() {
            agregar(s);
        }
        for s in venta_autos::informacion_negativa_positiva::datos::dimensiones(&dimension).iter() {
            agregar(s);
        }
        agregar("clientes");
        // La clave del cliente viene en la misma fila: el criterio de prefijos sale de aquí sin tocar el catálogo.
        agregar("clave-cliente");
        // Las fechas de formato no entran en la base: cada una es una lectura chica (servidor × fecha) y, dentro de la
        // base, multiplicaban las filas hasta cortar la extracción.
        let t = std::time::Instant::now();
        let p = red::peticiones();
        match lectura::extraer_base(http, &cliente.direccion_api, &token, esquema.clave, &ancha, &[artus::INDICADOR_DE_UNIDADES], desde_mes, hasta_mes).await {
            Ok(extraccion) => {
                let completa = extraccion.completa;
                let filas = extraccion.filas.len();
                match lectura::activar_base(extraccion, almacen.ruta()) {
                    Ok(_) => println!(
                        "  Extracción ancha: {filas} filas × {} dimensiones en {} ms ({} req){}; los criterios salen de la BD temporal.",
                        ancha.len(), t.elapsed().as_millis(), red::peticiones().saturating_sub(p),
                        if completa { "" } else { " · INCOMPLETA (tope de Artus)" }
                    ),
                    Err(e) => println!("  Aviso: no se pudo guardar la extracción ancha ({e}); cada criterio consulta a Artus."),
                }
            }
            Err(e) => println!("  Aviso: falló la extracción ancha ({e}); cada criterio consulta a Artus."),
        }
    }

    // Extracción en paralelo (controlada): todos los datasets a la vez.
    // Reintentos por dataset (3 intentos, backoff) para absorber fallos transitorios.
    macro_rules! reintentar {
        ($nombre:expr, $fut:expr) => {{
            let mut intento: u32 = 1;
            loop {
                let r = $fut.await;
                match r {
                    Ok(v) => break Ok(v),
                    Err(e) => {
                        let msg = e.to_string();
                        let no_reintentar = msg.contains("UNKNOWN_DIMENSION") || msg.contains("no válida para el cubo") || msg.contains("400 Bad Request");
                        if no_reintentar || intento >= 3 {
                            break Err(e);
                        }
                        let espera = 2u64 * u64::from(intento);
                        println!("  Aviso: {} falló (intento {}/3): {}. Reintento en {}s...", $nombre, intento, msg, espera);
                        tokio::time::sleep(std::time::Duration::from_secs(espera)).await;
                        intento += 1;
                    }
                }
            }
        }};
    }

    let p0 = red::peticiones();
    let (res_por_servidor, dms_de, res_dup, res_neg, res_hom, res_nulls, res_pref, res_form) = tokio::join!(
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=por_servidor_fut.await; println!("  extracción actualizada: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=dms_de_fut.await; println!("  extracción dms/backend: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("duplicados", venta_autos::informacion_duplicada::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes)); println!("  extracción duplicados: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("negativa_positiva", venta_autos::informacion_negativa_positiva::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes)); println!("  extracción negativa_positiva: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r = if faltan_h.is_empty() { reintentar!("homologación", homologacion::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &slugs_h_ref, desde_mes, hasta_mes)) } else { Err(format!("al cubo le faltan dimensiones: {}", faltan_h.join(", "))) }; println!("  extracción homologacion: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r = if faltan_n.is_empty() { reintentar!("nulls", homologacion::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &slugs_n_ref, desde_mes, hasta_mes)) } else { Err(format!("al cubo le faltan dimensiones: {}", faltan_n.join(", "))) }; println!("  extracción nulls: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r = if !prefijos_activos { Err("prefijos apagados".to_string()) } else { match lectura::leer_de_la_base(esquema.clave, &[&dimension, "clientes", "clave-cliente"], artus::INDICADOR_DE_UNIDADES, desde_mes, hasta_mes).and_then(|lectura| venta_autos::prefijos_claves::datos::clientes_con_clave_de_la_base(&lectura.filas, formato_prefijos)) { Some(desde_la_base) => Ok(desde_la_base), None => reintentar!("prefijos", venta_autos::prefijos_claves::datos::clientes_con_clave(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes, &cliente.identificador, formato_prefijos)) } }; if prefijos_activos { println!("  extracción prefijos: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); } r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("formato", datos_formato::observaciones(http, &cliente.direccion_api, &token, esquema.clave, &dimension, &campos_fecha, desde_mes, hasta_mes)); println!("  extracción formato: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
    );
    let _ = p0;

    let por_servidor = res_por_servidor?;

    // Persistir DMS (viene del backend) en la BD temporal: la evaluación no debe depender de memoria externa.
    almacen.guardar_json("dms", &serde_json::to_string(&dms_de).map_err(|e| e.to_string())?, true, None)?;

    let mut dias_con_movimiento: BTreeSet<NaiveDate> = BTreeSet::new();
    for act in por_servidor.values() {
        for d in &act.dias {
            if let Some(fecha) = calendario::leer_dia(d) { dias_con_movimiento.insert(fecha); }
        }
    }
    let fecha_esperada = calendario::ajustar_fecha_esperada_por_movimiento(fecha_esperada, hoy, &dias_con_movimiento);
    println!("  Fecha esperada efectiva (ajustada por movimiento): {fecha_esperada}");

    almacen.guardar_json(
        "actualizada_por_servidor",
        &serde_json::to_string(&por_servidor).map_err(|e| e.to_string())?,
        true,
        None,
    )?;

    let con_informacion: BTreeSet<String> = por_servidor.keys().cloned().collect();
    let sin_informacion = sin_informacion_en_la_ventana(&con_informacion, &dms_de);
    almacen.guardar_json(
        "actualizada_sin_informacion",
        &serde_json::to_string(&sin_informacion).map_err(|e| e.to_string())?,
        true,
        None,
    )?;

    #[derive(serde::Serialize)]
    struct DupTmp<'a> { filas: &'a Vec<venta_autos::informacion_duplicada::FilaDeUnidades>, completa: bool }
    match &res_dup {
        Ok((filas_dup, dup_completa)) => {
            almacen.guardar_json("duplicados", &serde_json::to_string(&DupTmp { filas: filas_dup, completa: *dup_completa }).map_err(|e| e.to_string())?, *dup_completa, None)?;
        }
        Err(e) => {
            println!("  Aviso extracción duplicados: {e}");
            almacen.guardar_json("duplicados", "{\"error\":true}", false, Some(&e.to_string()))?;
        }
    }

    match &res_hom {
        Ok((filas_hom, hom_completa)) => {
            almacen.guardar_filas("homologacion", &DatasetFilas { filas: filas_hom.clone(), completa: *hom_completa })?;
        }
        Err(e) => {
            println!("  Aviso extracción homologación: {e}");
            almacen.guardar_json("homologacion_err", "{\"error\":true}", false, Some(&e.to_string()))?;
        }
    }

    match &res_nulls {
        Ok((filas_nulls, nulls_completa)) => {
            almacen.guardar_filas("nulls", &DatasetFilas { filas: filas_nulls.clone(), completa: *nulls_completa })?;
        }
        Err(e) => {
            println!("  Aviso extracción nulls: {e}");
            almacen.guardar_json("nulls_err", "{\"error\":true}", false, Some(&e.to_string()))?;
        }
    }

    #[derive(serde::Serialize)]
    struct NegTmp<'a> { filas: &'a Vec<venta_autos::informacion_negativa_positiva::FilaDeMovimiento>, completa: bool }
    match &res_neg {
        Ok((filas_neg, neg_completa)) => {
            almacen.guardar_json("negativa_positiva", &serde_json::to_string(&NegTmp { filas: filas_neg, completa: *neg_completa }).map_err(|e| e.to_string())?, *neg_completa, None)?;
        }
        Err(e) => {
            println!("  Aviso extracción negativa/positiva: {e}");
            almacen.guardar_json("negativa_positiva", "{\"error\":true}", false, Some(&e.to_string()))?;
        }
    }

    match res_pref {
        _ if !prefijos_activos => {}
        Ok(c) => { almacen.guardar_json("prefijos", &serde_json::to_string(&c).map_err(|e| e.to_string())?, c.completa, None)?; }
        Err(e) => { println!("  Aviso extracción prefijos: {e}"); almacen.guardar_json("prefijos", "{\"error\":true}", false, Some(&e.to_string()))?; }
    }

    match res_form {
        Ok((obs, incompletos, peticiones)) => {
            #[derive(serde::Serialize)]
            struct FormatoTmp<'a> { observaciones: &'a Vec<venta_autos::formato_datos::Observacion>, incompletos: &'a Vec<String>, peticiones: usize }
            let tmp = FormatoTmp { observaciones: &obs, incompletos: &incompletos, peticiones };
            almacen.guardar_json("formato", &serde_json::to_string(&tmp).map_err(|e| e.to_string())?, incompletos.is_empty(), None)?;
        }
        Err(e) => { println!("  Aviso extracción formato: {e}"); almacen.guardar_json("formato", "{\"error\":true}", false, Some(&e.to_string()))?; }
    }

    let ms_extraccion = t_extraccion.elapsed().as_millis();
    println!("  Extracción completada y guardada en BD temporal ({} ms).", ms_extraccion);
    println!("  Sesión de extracción cerrada: no se harán más consultas a Artus; la evaluación lee solo la BD temporal.");

    // ===== Evaluación: cada criterio lee desde la BD temporal (sin API) =====

    // El DMS también se lee de la BD temporal (no de memoria).
    let dms_de: BTreeMap<String, String> =
        serde_json::from_str(&almacen.leer_json("dms")?.json).map_err(|e| e.to_string())?;

    // Criterio 1
    let t = std::time::Instant::now();
    let por_servidor_db: std::collections::BTreeMap<String, artus::ActividadDeServidor> =
        serde_json::from_str(&almacen.leer_json("actualizada_por_servidor")?.json).map_err(|e| e.to_string())?;
    let sin_info_db: Vec<SinInformacion> =
        serde_json::from_str(&almacen.leer_json("actualizada_sin_informacion")?.json).map_err(|e| e.to_string())?;
    let observados: Vec<ServidorObservado> = por_servidor_db
        .into_iter()
        .map(|(servidor, actividad)| {
            let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| "(sin DMS)".to_string());
            ServidorObservado { servidor, dias: actividad.dias, unidades: actividad.unidades, dms }
        })
        .collect();
    let veredicto = informacion_actualizada_con_sin_informacion(&observados, &sin_info_db, fecha_esperada);
    println!("  Venta Autos -> Información actualizada (dimensión \"{dimension}\"):");
    for dms in &veredicto.dms {
        println!("    DMS {} -> {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            let ultimo = servidor.ultimo_dia.map(|dia| dia.format("%Y/%m/%d").to_string()).unwrap_or_else(|| "sin fecha válida".to_string());
            match servidor.calificacion {
                Some(nota) => {
                    let estado = if servidor.al_dia { "al día" } else { "ATRASADO" };
                    println!("      - {}: último día {ultimo} -> {estado} -> {nota:.0}", servidor.servidor);
                }
                None => println!("      - {}: sin información en la ventana, no se califica -> {}", servidor.servidor, servidor.nota.as_deref().unwrap_or("")),
            }
        }
    }
    println!("  Calificación del criterio: {:.2} / 10 (todo o nada: 10 si todos llegan al día; 0 si uno no llega)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let criterio_informacion = con_tiempo(salida::criterio_de_informacion(&veredicto), t.elapsed().as_millis());

    // Criterio 3: duplicados
    let t = std::time::Instant::now();
    let criterio_duplicados = match almacen.leer_json("duplicados") {
        Ok(ds) if ds.extra.is_none() => {
            #[derive(serde::Deserialize)]
            struct DupTmpR { filas: Vec<venta_autos::informacion_duplicada::FilaDeUnidades>, completa: bool }
            match serde_json::from_str::<DupTmpR>(&ds.json) {
                Ok(dup_tmp) => {
                    avisar_si_incompleta("duplicados", dup_tmp.completa);
                    let ver_dup = venta_autos::informacion_duplicada::duplicados(&dup_tmp.filas, &dms_de);
                    println!("  Venta Autos -> Información duplicada ({} filas, desde {}):", dup_tmp.filas.len(), desde_mes);
                    for dms in &ver_dup.dms { println!("    DMS {} -> {:.2}", dms.dms, Nota(dms.calificacion));
                        for servidor in &dms.servidores { println!("      - {}: {:.2} -> {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota); } }
                    println!("  Calificación de duplicados: {:.2} / 10 (promedio de DMS)", Nota(ver_dup.calificacion));
                    println!("  {}", ver_dup.motivo);
                    let mut c = salida::criterio_de_duplicados(&ver_dup);
                    if !dup_tmp.completa { salida::marcar_lectura_incompleta(&mut c, "duplicados"); }
                    con_tiempo(c, t.elapsed().as_millis())
                }
                Err(e) => con_tiempo(sin_evaluar("Información duplicada", &e.to_string()), t.elapsed().as_millis()),
            }
        }
        Ok(ds) => con_tiempo(sin_evaluar("Información duplicada", ds.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis()),
        Err(e) => con_tiempo(sin_evaluar("Información duplicada", &e), t.elapsed().as_millis()),
    };

    // Criterio 2 y 5: homologación y nulls (desde BD temporal)
    let t = std::time::Instant::now();
    let criterio_homologacion = if let Ok(ds_err) = almacen.leer_json("homologacion_err") {
        con_tiempo(sin_evaluar("Homologación", ds_err.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis())
    } else {
        match almacen.leer_filas("homologacion") {
            Ok(ds_hom) => {
                avisar_si_incompleta("homologación", ds_hom.completa);
                let mut c = imprimir_homologacion(&ds_hom.filas, desde_mes, &dms_de);
                if !ds_hom.completa { salida::marcar_lectura_incompleta(&mut c, "homologación"); }
                con_tiempo(c, t.elapsed().as_millis())
            }
            Err(e) => con_tiempo(sin_evaluar("Homologación", &e), t.elapsed().as_millis()),
        }
    };

    let t = std::time::Instant::now();
    let hay_tipo_de_movimiento = artus::dimensiones_que_faltan(&["tipo-movimiento"], &esquema.dimensiones).is_empty();
    let (leido_por_otros, otros_completos) = lo_leido_por_otros_criterios_de_venta(&almacen, hay_tipo_de_movimiento);
    let criterio_nulls = if let Ok(ds_err) = almacen.leer_json("nulls_err") {
        con_tiempo(sin_evaluar("Nulls, NA o vacíos", ds_err.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis())
    } else {
        match almacen.leer_filas("nulls") {
            Ok(ds_nulls) => {
                avisar_si_incompleta("nulos", ds_nulls.completa);
                let mut c = imprimir_nulls(&ds_nulls.filas, desde_mes, &dms_de, &leido_por_otros);
                if !ds_nulls.completa || !otros_completos { salida::marcar_lectura_incompleta(&mut c, "nulos"); }
                con_tiempo(c, t.elapsed().as_millis())
            }
            Err(e) => con_tiempo(sin_evaluar("Nulls, NA o vacíos", &e), t.elapsed().as_millis()),
        }
    };

    // Prefijos
    let t = std::time::Instant::now();
    let criterio_prefijos = if !prefijos_activos { None } else { Some(match almacen.leer_json("prefijos") {
        Ok(ds) if ds.extra.is_none() => {
            match serde_json::from_str::<venta_autos::prefijos_claves::datos::ClientesConClave>(&ds.json) {
                Ok(clientes) => {
                    avisar_si_incompleta("prefijos", clientes.completa);
                    if !clientes.sin_ubicar.is_empty() {
                        println!("  Aviso: {} nombres de clientes no se encontraron en el catálogo y no entran en la evaluación de prefijos (ej.: {}).",
                            clientes.sin_ubicar.len(),
                            clientes.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", "));
                    }
                    let ver = venta_autos::prefijos_claves::prefijos(&clientes.filas, formato_prefijos, &dms_de);
                    println!("  Clientes -> Prefijos de clave ({} clientes del mes, desde {}):", clientes.clientes_del_mes, desde_mes);
                    for dms in &ver.dms {
                        println!("    DMS {} -> {}", dms.dms, nota_o_sin_nota(dms.calificacion));
                        for servidor in &dms.servidores {
                            println!("      - {}: {} -> {}", servidor.servidor, nota_o_sin_nota(servidor.calificacion), servidor.nota);
                        }
                    }
                    println!("  Calificación de prefijos: {} (promedio de DMS con nota; por servidor 10 o 5)", match ver.calificacion { Some(n) => format!("{n:.2} / 10"), None => "sin nota".to_string() });
                    println!("  {}", ver.motivo);
                    let mut c = salida::criterio_de_prefijos(&ver);
                    if !clientes.completa { salida::marcar_lectura_incompleta(&mut c, "prefijos"); }
                    con_tiempo(c, t.elapsed().as_millis())
                }
                Err(e) => con_tiempo(sin_evaluar("Prefijos en claves de Clientes", &e.to_string()), t.elapsed().as_millis()),
            }
        }
        Ok(ds) => con_tiempo(sin_evaluar("Prefijos en claves de Clientes", ds.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis()),
        Err(e) => con_tiempo(sin_evaluar("Prefijos en claves de Clientes", &e), t.elapsed().as_millis()),
    }) };

    // Formato
    let t = std::time::Instant::now();
    let criterio_formato = match almacen.leer_json("formato") {
        Ok(ds) if ds.extra.is_none() => {
            #[derive(serde::Deserialize)]
            struct FormatoTmp {
                observaciones: Vec<venta_autos::formato_datos::Observacion>,
                incompletos: Vec<String>,
                peticiones: usize,
            }
            match serde_json::from_str::<FormatoTmp>(&ds.json) {
                Ok(tmp) => {
                    let ver = venta_autos::formato_datos::formato_de_datos(&tmp.observaciones, &dms_de);
                    println!("  Venta Autos -> Formato de datos ({} campos, {} observaciones, {} peticiones, desde {}):", campos_fecha.len(), tmp.observaciones.len(), tmp.peticiones, desde_mes);
                    for dms in &ver.dms {
                        println!("    DMS {} -> {:.2}", dms.dms, Nota(dms.calificacion));
                        for servidor in &dms.servidores {
                            println!("      - {}: {:.2} -> {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
                        }
                    }
                    if !tmp.incompletos.is_empty() {
                        println!("  Campos incompletos (tope de 5000 filas): {}", tmp.incompletos.join(", "));
                    }
                    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", Nota(ver.calificacion));
                    println!("  {}", ver.motivo);
                    let mut c = salida::criterio_de_formato(&ver);
                    if !tmp.incompletos.is_empty() { salida::marcar_lectura_incompleta(&mut c, "formato de datos"); }
                    con_tiempo(c, t.elapsed().as_millis())
                }
                Err(e) => con_tiempo(sin_evaluar("Formato de datos", &e.to_string()), t.elapsed().as_millis()),
            }
        }
        Ok(ds) => con_tiempo(sin_evaluar("Formato de datos", ds.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis()),
        Err(e) => con_tiempo(sin_evaluar("Formato de datos", &e), t.elapsed().as_millis()),
    };

    // Negativa/positiva
    let t = std::time::Instant::now();
    let criterio_negativa_positiva = match almacen.leer_json("negativa_positiva") {
        Ok(ds) if ds.extra.is_none() => {
            #[derive(serde::Deserialize)]
            struct NegTmpR { filas: Vec<venta_autos::informacion_negativa_positiva::FilaDeMovimiento>, completa: bool }
            match serde_json::from_str::<NegTmpR>(&ds.json) {
                Ok(neg_tmp) => {
                    avisar_si_incompleta("negativa o positiva", neg_tmp.completa);
                    let ver_neg = venta_autos::informacion_negativa_positiva::negativa_o_positiva(&neg_tmp.filas, &dms_de);
                    println!("  Venta Autos -> Información negativa o positiva ({} filas, desde {}):", neg_tmp.filas.len(), desde_mes);
                    for dms in &ver_neg.dms { println!("    DMS {} -> {:.2}", dms.dms, Nota(dms.calificacion));
                        for servidor in &dms.servidores {
                            let fallan: Vec<&str> = servidor.companias.iter().filter(|c| !c.cumple).map(|c| c.compania.as_str()).collect();
                            let detalle = if fallan.is_empty() { "cumple".to_string() } else { format!("fuera de 10%: {}", fallan.join(", ")) };
                            println!("      - {}: {:.2} -> {detalle}", servidor.servidor, Nota(servidor.calificacion));
                        } }
                    println!("  Calificación de negativa o positiva: {:.2} / 10 (promedio de DMS)", Nota(ver_neg.calificacion));
                    println!("  {}", ver_neg.motivo);
                    let mut c = salida::criterio_de_negativa_o_positiva(&ver_neg);
                    if !neg_tmp.completa { salida::marcar_lectura_incompleta(&mut c, "negativa o positiva"); }
                    con_tiempo(c, t.elapsed().as_millis())
                }
                Err(e) => con_tiempo(sin_evaluar("Información negativa o positiva", &e.to_string()), t.elapsed().as_millis()),
            }
        }
        Ok(ds) => con_tiempo(sin_evaluar("Información negativa o positiva", ds.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis()),
        Err(e) => con_tiempo(sin_evaluar("Información negativa o positiva", &e), t.elapsed().as_millis()),
    };

    let mut criterios = vec![
        criterio_informacion,
        criterio_homologacion,
        criterio_duplicados,
        criterio_nulls,
        criterio_formato,
        criterio_negativa_positiva,
    ];
    criterios.extend(criterio_prefijos);
    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    let mut criterios = criterios;
    redactar_criterios_con_claude(&mut criterios, "Venta Autos").await;
    let cubo = salida::cubo("Venta Autos", hoy, fecha_esperada, criterios);
    println!("  Tiempo por criterio (ms):");
    for c in &cubo.criterios {
        println!("    - {}: {} ms", c.criterio, c.tiempo_ms.unwrap_or(0));
    }
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio_de_la_evaluacion.elapsed()),
        cubo,
    };
    let ruta = salida::guardar(&cliente.identificador, &archivo)?;
    println!("  Archivo guardado: {}", ruta.display());
    println!(
        "  Peticiones a Artus en esta corrida: {} (en esta sesión de programa: {}).",
        red::peticiones() - peticiones_al_inicio,
        red::peticiones()
    );

    // Limpiar BD temporal (primero se cierra la base ancha, que usa el mismo archivo)
    lectura::desactivar_base();
    let ruta_bd = almacen.ruta().to_path_buf();
    match almacen.borrar() {
        Ok(_) => println!("  BD temporal eliminada: {}", ruta_bd.display()),
        Err(e) => println!("  Aviso: no se pudo eliminar BD temporal {}: {e}", ruta_bd.display()),
    }

    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Cubo «Venta Servicio y Refacciones»: criterio de información actualizada sobre el indicador de Venta ($).
/// Todo o nada por servidor (Company): con uno que no llegue al día hábil anterior, el criterio vale 0.
/// Se guarda en `evaluaciones/venta servicio y refacciones/<CLIENTE>.json`. Aún no se manda al backend: el envío
/// de este cubo no está definido.
async fn evaluar_servicio_y_refacciones(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    use venta_servicio_refacciones::informacion_actualizada::{
        ServidorObservado as ObservadoDeServicio, SinInformacion as SinInformacionDeServicio,
        informacion_actualizada_con_sin_informacion as actualizada_de_servicio,
    };

    let inicio = std::time::Instant::now();
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.nombre == artus::NOMBRE_DEL_CUBO_DE_SERVICIO) {
        println!("  No tiene el cubo \"Venta Servicio y Refacciones\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Venta Servicio y Refacciones:");
    let Some(esquema) = artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_SERVICIO).await?
    else {
        return Err("el catálogo trae \"Venta Servicio y Refacciones\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de servicio no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    for requerido in [artus::DIMENSION_DEL_DIA, artus::INDICADOR_DE_VENTA] {
        let existe = esquema.dimensiones.iter().any(|d| d == requerido)
            || esquema.indicadores.iter().any(|i| i == requerido);
        if !existe {
            return Err(format!("al cubo de servicio le falta \"{requerido}\""));
        }
    }

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;

    // ===== Base temporal, igual que Venta Autos: una sola lectura del mes con las dimensiones de los criterios. Sin
    // fechas ni folios (multiplican las filas y cortan la lectura): las fechas se leen campo por campo y los folios de
    // duplicados siguen con su lectura por servidor. Homologación y nulos salen de la base. =====
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);
    let almacen_servicio = AlmacenTemporal::crear(&cliente.identificador, "VentaServicio")?;
    lectura::desactivar_base();
    {
        let mut ancha: Vec<String> = vec![dimension.clone()];
        for slug in venta_servicio_refacciones::DIMENSIONES_DE_LA_BASE {
            let en_cubo = artus::slug_en_cubo(slug);
            if esquema.dimensiones.contains(&en_cubo) && !ancha.contains(&en_cubo) {
                ancha.push(en_cubo);
            }
        }
        let t = std::time::Instant::now();
        let p = red::peticiones();
        match lectura::extraer_base(http, &cliente.direccion_api, &token, esquema.clave, &ancha, &[artus::INDICADOR_DE_VENTA], desde_mes, hasta_mes).await {
            Ok(extraccion) => {
                let completa = extraccion.completa;
                let filas = extraccion.filas.len();
                match lectura::activar_base(extraccion, almacen_servicio.ruta()) {
                    Ok(_) => println!(
                        "  Extracción ancha: {filas} filas × {} dimensiones en {} ms ({} req){}; los criterios salen de la BD temporal.",
                        ancha.len(),
                        t.elapsed().as_millis(),
                        red::peticiones().saturating_sub(p),
                        if completa { "" } else { " · INCOMPLETA (Artus cortó un día de un servidor)" }
                    ),
                    Err(e) => println!("  Aviso: no se pudo guardar la extracción ancha ({e}); cada criterio consulta a Artus."),
                }
            }
            Err(e) => println!("  Aviso: falló la extracción ancha ({e}); cada criterio consulta a Artus."),
        }
    }

    let desde = calendario::inicio_de_la_revision(hoy);
    let hasta = hoy + Days::new(1);
    let por_servidor = artus::dias_por_servidor_con_indicador(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        &dimension,
        artus::INDICADOR_DE_VENTA,
        desde,
        hasta,
    )
    .await?;

    // Regla de lunes y fin de semana: la fecha esperada se ajusta con los días que tuvieron venta.
    let mut dias_con_movimiento: BTreeSet<NaiveDate> = BTreeSet::new();
    for actividad in por_servidor.values() {
        dias_con_movimiento.extend(actividad.dias.iter().filter_map(|d| calendario::leer_dia(d)));
    }
    let fecha_esperada = calendario::ajustar_fecha_esperada_por_movimiento(fecha_esperada, hoy, &dias_con_movimiento);
    println!("  Fecha esperada efectiva: {fecha_esperada}");

    // Servidores del DMS sin venta en el mes en curso: no se califican (no hay ninguna fecha que anotar: ya se leyó
    // todo el mes, así que no se vuelve a consultar a Artus).
    let faltantes: Vec<(&String, &String)> = dms_de.iter().filter(|(s, _)| !por_servidor.contains_key(*s)).collect();
    let historia: BTreeMap<String, artus::ActividadDeServidor> = BTreeMap::new();
    let sin_informacion: Vec<SinInformacionDeServicio> = faltantes
        .into_iter()
        .map(|(servidor, dms)| SinInformacionDeServicio {
            servidor: servidor.clone(),
            dms: dms.clone(),
            ultimo_dia: historia
                .get(servidor)
                .and_then(|a| a.dias.iter().filter_map(|d| calendario::leer_dia(d)).max()),
        })
        .collect();

    // Servidores con actividad en la ventana: se reutilizan para partir las lecturas cortadas sin enumerarlos otra vez.
    let servidores: Vec<String> = por_servidor.keys().cloned().collect();
    let observados: Vec<ObservadoDeServicio> = por_servidor
        .into_iter()
        .map(|(servidor, actividad)| {
            let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| "(sin DMS)".to_string());
            ObservadoDeServicio { servidor, dias: actividad.dias, unidades: actividad.unidades, dms }
        })
        .collect();
    let veredicto = actualizada_de_servicio(&observados, &sin_informacion, fecha_esperada);
    println!("    Información actualizada (dimensión \"{dimension}\", indicador Venta $):");
    for dms in &veredicto.dms {
        println!("      DMS {} -> {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            let ultimo = servidor.ultimo_dia.map(|d| d.format("%Y/%m/%d").to_string()).unwrap_or_else(|| "sin fecha válida".to_string());
            match servidor.calificacion {
                Some(nota) => {
                    let estado = if servidor.al_dia { "al día" } else { "ATRASADO" };
                    println!("        - {}: último día {ultimo} -> {estado} -> {nota:.0}", servidor.servidor);
                }
                None => println!("        - {}: sin información en la ventana -> {}", servidor.servidor, servidor.nota.as_deref().unwrap_or("")),
            }
        }
    }
    println!("    Calificación: {:.2} / 10 · {}", Nota(veredicto.calificacion), veredicto.motivo);

    let criterio = con_tiempo(salida::criterio_de_informacion_de_servicio(&veredicto), inicio.elapsed().as_millis());

    // Homologación: seis dimensiones sin NA, sobre Venta ($) del mes. Si falla, queda sin nota y el cliente sigue.
    // ===== Los criterios se leen acotados: cada uno pide solo las dimensiones que evalúa y, si una lectura se corta,
    // se reparte por los servidores ya conocidos (sin extracción ancha). =====
    let fut_homologacion = async {
        let t = std::time::Instant::now();
        let (presentes, omitidas) =
            venta_servicio_refacciones::homologacion::dimensiones_disponibles(&esquema.dimensiones);
        // Lo que aquí se usa y Nulls no lee por su cuenta (Marca sucursal y Clase Tipo Orden) también cuenta en Nulls.
        let mut leido = Vec::new();
        // Sin dimensiones que leer no falta nada; con ellas, queda completo solo si la lectura llega entera.
        let mut completo = presentes.is_empty();
        let criterio_homologacion = if presentes.is_empty() {
            sin_evaluar("Homologación", "al cubo le faltan las dimensiones de homologación")
        } else {
            match venta_servicio_refacciones::homologacion::filas_de_dimensiones(
                http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes, &presentes,
            )
            .await
            {
                Ok((filas, completa)) => {
                    avisar_si_incompleta("homologación", completa);
                    completo = completa;
                    let columna_venta = presentes.len() + 1;
                    for (posicion, (slug, nombre)) in presentes.iter().enumerate() {
                        if !matches!(*slug, "marca-sucursal" | "clase-tipo-orden") {
                            continue;
                        }
                        for fila in &filas {
                            let venta = venta_autos::homologacion::unidades_de_fila(fila, columna_venta).unwrap_or(0.0);
                            let servidor = venta_autos::homologacion::celda(fila, 0);
                            let valor = venta_autos::homologacion::celda(fila, posicion + 1);
                            inventario_autos::nulos::anotar(&mut leido, nombre, servidor, valor, venta);
                        }
                    }
                    let ver = venta_servicio_refacciones::homologacion::homologacion_con_dimensiones(
                        &filas, &presentes, &omitidas, &dms_de,
                    );
                    println!("    Homologación ({} filas, desde {desde_mes}): {:.2} / 10 · {}", filas.len(), Nota(ver.calificacion), ver.motivo);
                    for dms in &ver.dms {
                        for servidor in &dms.servidores {
                            println!("        - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
                        }
                    }
                    let mut c = salida::criterio_de_homologacion(&ver);
                    if !completa {
                        salida::marcar_lectura_incompleta(&mut c, "homologación");
                    }
                    c
                }
                Err(e) => sin_evaluar("Homologación", &e),
            }
        };
        (con_tiempo(criterio_homologacion, t.elapsed().as_millis()), leido, completo)
    };

    // Nulos, NA o vacíos: seis dimensiones sobre Venta ($) del mes. Se califica al final, con lo que leen los demás.
    let fut_nulos = async {
        let t = std::time::Instant::now();
        let mut pedidas_nulos: Vec<&str> = vec![dimension.as_str()];
        pedidas_nulos.extend(venta_servicio_refacciones::nulls_na_vacios::DIMENSIONES.iter().map(|(slug, _)| *slug));
        let faltan_nulos = artus::dimensiones_que_faltan(&pedidas_nulos, &esquema.dimensiones);
        let lectura = if !faltan_nulos.is_empty() {
            Err(format!("al cubo le faltan dimensiones: {}", faltan_nulos.join(", ")))
        } else {
            venta_servicio_refacciones::nulls_na_vacios::filas_por_dimension(
                http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes, &servidores,
            )
            .await
        };
        (lectura, t.elapsed().as_millis())
    };

    // Formato de datos: campos con FECHA en el nombre, leídos sobre Venta ($) del mes.
    let fut_formato = async {
        let t = std::time::Instant::now();
        let campos_de_fecha: Vec<venta_servicio_refacciones::formato_datos::Campo> = esquema
            .nombres_de_dimensiones
            .iter()
            .filter(|(slug, _)| slug != &dimension)
            .map(|(slug, nombre)| venta_servicio_refacciones::formato_datos::Campo { slug: slug.clone(), nombre: nombre.clone() })
            .filter(venta_servicio_refacciones::formato_datos::es_campo_de_fecha)
            .collect();
        let mut leido = Vec::new();
        let mut completo = false;
        let criterio_formato = match venta_servicio_refacciones::formato_datos::datos::observaciones(
            http, &cliente.direccion_api, &token, esquema.clave, &dimension, &campos_de_fecha, desde_mes, hasta_mes,
        )
        .await
        {
            Ok((observaciones, incompletos, peticiones)) => {
                completo = incompletos.is_empty();
                for observacion in &observaciones {
                    inventario_autos::nulos::anotar(&mut leido, &observacion.campo.nombre, Some(&observacion.servidor), observacion.valor.as_deref(), 0.0);
                }
                let ver = venta_servicio_refacciones::formato_datos::formato_de_datos(&observaciones, &dms_de);
                println!("    Formato de datos ({} campos de fecha, {} observaciones, {} peticiones, desde {desde_mes}): {:.2} / 10 · {}", campos_de_fecha.len(), observaciones.len(), peticiones, Nota(ver.calificacion), ver.motivo);
                for dms in &ver.dms {
                    for servidor in &dms.servidores {
                        println!("        - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
                    }
                }
                let mut c = salida::criterio_de_formato_de_servicio(&ver);
                if !incompletos.is_empty() {
                    println!("    Campos incompletos (tope de 5000 filas): {}", incompletos.join(", "));
                    salida::marcar_lectura_incompleta(&mut c, "formato de datos");
                }
                c
            }
            Err(e) => sin_evaluar("Formato de datos", &e),
        };
        (con_tiempo(criterio_formato, t.elapsed().as_millis()), leido, completo)
    };

    // Prefijos: tres vistas (Clientes y dos de Refacción); toda clave debe traer prefijo antes del primer guion.
    let fut_prefijos = async {
        if !evaluar_prefijos_activo() {
            return None;
        }
        let t = std::time::Instant::now();
        let criterio_prefijos = if !artus::dimensiones_que_faltan(&["sub-tipo-venta", "tipo-venta-serv-most", "clientes", "refaccion"], &esquema.dimensiones).is_empty() {
            sin_evaluar("Prefijos en dimensiones claves", "al cubo le faltan dimensiones para las vistas de prefijos")
        } else {
            let formato = venta_autos::prefijos_claves::formato_de_cliente(&cliente.identificador);
            let lecturas = venta_servicio_refacciones::prefijos_claves::leer_vistas(
                http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes, &cliente.identificador, formato,
            )
            .await;
            let mut leidas = Vec::new();
            let mut errores = Vec::new();
            for lectura in lecturas {
                match lectura {
                    Ok(l) => leidas.push(l),
                    Err(e) => errores.push(e),
                }
            }
            if !errores.is_empty() {
                sin_evaluar("Prefijos en dimensiones claves", &errores.join(" | "))
            } else {
                for l in &leidas {
                    avisar_si_incompleta("prefijos", l.datos.completa);
                    if !l.datos.sin_ubicar.is_empty() {
                        println!("  Aviso: {} nombres de «{}» no se encontraron en el catálogo (ej.: {}).", l.datos.sin_ubicar.len(), l.nombre, l.datos.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", "));
                    }
                }
                let ver = venta_servicio_refacciones::prefijos_claves::prefijos_de_servicio(&leidas, formato, &dms_de);
                println!("    Prefijos en claves: {} · {}", match ver.calificacion { Some(n) => format!("{n:.2} / 10"), None => "sin nota".to_string() }, ver.motivo);
                for dms in &ver.dms {
                    for servidor in &dms.servidores {
                        println!("        - {}: {} · {}", servidor.servidor, servidor.calificacion.map(|n| format!("{n:.0}")).unwrap_or_else(|| "sin nota".into()), servidor.nota);
                    }
                }
                let mut c = salida::criterio_de_prefijos_de_servicio(&ver);
                if leidas.iter().any(|l| !l.datos.completa) {
                    salida::marcar_lectura_incompleta(&mut c, "prefijos");
                }
                c
            }
        };
        Some(con_tiempo(criterio_prefijos, t.elapsed().as_millis()))
    };

    // Información duplicada: Cantidad Ordenes Reparacion Facturadas por compañía, sucursal, folio de orden y de factura.
    let fut_duplicados = async {
        let t = std::time::Instant::now();
        let mut pedidas_dup: Vec<&str> = vec![dimension.as_str()];
        pedidas_dup.extend(venta_servicio_refacciones::informacion_duplicada::DIMENSIONES);
        let faltan_dup = artus::dimensiones_que_faltan(&pedidas_dup, &esquema.dimensiones);
        let mut leido = Vec::new();
        let mut completo = !faltan_dup.is_empty()
            || !esquema.indicadores.iter().any(|i| i == venta_servicio_refacciones::informacion_duplicada::INDICADOR);
        let criterio_duplicados = if !faltan_dup.is_empty() {
            sin_evaluar("Información duplicada", &format!("al cubo le faltan dimensiones: {}", faltan_dup.join(", ")))
        } else if !esquema.indicadores.iter().any(|i| i == venta_servicio_refacciones::informacion_duplicada::INDICADOR) {
            sin_evaluar("Información duplicada", "al cubo le falta el indicador Cantidad Ordenes Reparacion Facturadas")
        } else {
            match venta_servicio_refacciones::informacion_duplicada::filas_de_servidores(
                http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hasta_mes, &servidores,
            )
            .await
            {
                Ok((filas, completa)) => {
                    avisar_si_incompleta("duplicados", completa);
                    completo = completa;
                    for fila in filas.iter().filter(|fila| fila.ordenes.abs() > 1e-9) {
                        let servidor = fila.servidor.as_deref();
                        inventario_autos::nulos::anotar(&mut leido, "Folio de orden", servidor, fila.folio_orden.as_deref(), fila.ordenes);
                        inventario_autos::nulos::anotar(&mut leido, "Folio de factura", servidor, fila.folio_factura.as_deref(), fila.ordenes);
                    }
                    let ver = venta_servicio_refacciones::informacion_duplicada::duplicados(&filas, &dms_de);
                    println!("    Información duplicada ({} filas, desde {desde_mes}): {:.2} / 10 · {}", filas.len(), Nota(ver.calificacion), ver.motivo);
                    for dms in &ver.dms {
                        for servidor in &dms.servidores {
                            println!("        - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
                        }
                    }
                    let mut c = salida::criterio_de_duplicados_de_servicio(&ver);
                    if !completa {
                        salida::marcar_lectura_incompleta(&mut c, "duplicados");
                    }
                    c
                }
                Err(e) => sin_evaluar("Información duplicada", &e),
            }
        };
        (con_tiempo(criterio_duplicados, t.elapsed().as_millis()), leido, completo)
    };

    let (
        (criterio_homologacion, de_homologacion, homologacion_completa),
        (lectura_de_nulos, tiempo_de_nulos),
        (criterio_formato, de_formato, formato_completo),
        criterio_prefijos,
        (criterio_duplicados, de_duplicados, duplicados_completos),
    ) = tokio::join!(fut_homologacion, fut_nulos, fut_formato, fut_prefijos, fut_duplicados);

    let negativa = criterio_de_negativa_de_servicio(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.dimensiones,
        &dms_de,
    )
    .await;
    let (negativa, de_negativa, negativa_completa) = match negativa {
        Ok((criterio, leido, completa)) => (Some(criterio), leido, completa),
        Err(error) => {
            println!("  Información negativa o positiva (Venta Servicio y Refacciones): {error}");
            let no_aplica = !artus::dimensiones_que_faltan(&["companias", "tipo-de-movimiento"], &esquema.dimensiones).is_empty();
            (None, Vec::new(), no_aplica)
        }
    };

    // Nulls abarca todo lo que se usa en la evaluación: a sus seis dimensiones se suma lo que leyeron los demás.
    let t = std::time::Instant::now();
    let criterio_nulos = match lectura_de_nulos {
        Ok((lecturas, completa)) => {
            avisar_si_incompleta("nulos", completa);
            let mut ver = venta_servicio_refacciones::nulls_na_vacios::nulls_por_dimension(&lecturas, &dms_de);
            let filas: usize = lecturas.iter().map(|l| l.filas.len()).sum();
            let otros: Vec<inventario_autos::nulos::CampoAdicional> =
                [de_homologacion, de_formato, de_duplicados, de_negativa].into_iter().flatten().collect();
            inventario_autos::nulos::sumar_campos(&mut ver, &otros, &dms_de, TEXTOS_CON_VALORES_PERMITIDOS);
            println!("    Nulls, NA o vacíos ({} filas por dimensión, desde {desde_mes}): {:.2} / 10 · {}", filas, Nota(ver.calificacion), ver.motivo);
            for dms in &ver.dms {
                for servidor in &dms.servidores {
                    println!("        - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
                }
            }
            let mut c = salida::criterio_de_nulls_de_servicio(&ver);
            if !(completa && homologacion_completa && formato_completo && duplicados_completos && negativa_completa) {
                salida::marcar_lectura_incompleta(&mut c, "nulos");
            }
            c
        }
        Err(e) => sin_evaluar("Nulls, NA o vacíos", &e),
    };
    let criterio_nulos = con_tiempo(criterio_nulos, tiempo_de_nulos + t.elapsed().as_millis());

    let mut criterios_servicio = vec![criterio, criterio_homologacion, criterio_nulos, criterio_formato, criterio_duplicados];
    if let Some(criterio_prefijos) = criterio_prefijos {
        criterios_servicio.insert(4, criterio_prefijos);
    }
    criterios_servicio.extend(negativa);
    redactar_criterios_con_claude(&mut criterios_servicio, "Venta Servicio y Refacciones").await;
    let cubo = salida::cubo("Venta Servicio y Refacciones", hoy, fecha_esperada, criterios_servicio);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta = salida::guardar_en(&salida::CARPETA_DE_SERVICIO, &cliente.identificador, &archivo)?;
    println!("  Archivo guardado: {} ({} peticiones)", ruta.display(), red::peticiones() - peticiones_al_inicio);
    // Se manda al backend con el nombre del cubo «Venta Servicio y Refacciones» (el backend crea una evaluación por DMS).
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Cubo «Inventario Autos»: criterio de información actualizada, por servidor (Company) y con Uds Existencia distinta de 0.
/// Cada servidor usa la ruta de su DMS: SIA, QUITER e INTEGRAL van por Fecha Entrada Inventario; los demás por FechaFinOP
/// si el cubo la trae, y si no, por Fecha Entrada Inventario (ver `inventario_autos::informacion_actualizada`). Cada campo
/// de fecha se lee una sola vez, y solo si hay servidores que lo usan. `RUTA_INVENTARIO=entrada` o `fin-op` fuerza una ruta
/// para todos. Se guarda en `evaluaciones/inventario autos/<CLIENTE>.json`.
async fn evaluar_inventario_autos(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    use inventario_autos::informacion_actualizada::{
        Ruta, ServidorObservado, forzada_desde_env, informacion_actualizada, observar,
        ruta_del_servidor, servidores_sin_informacion,
    };

    let inicio = std::time::Instant::now();
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.nombre == artus::NOMBRE_DEL_CUBO_DE_INVENTARIO) {
        println!("  No tiene el cubo \"Inventario Autos\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Inventario Autos:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_INVENTARIO).await?
    else {
        return Err("el catálogo trae \"Inventario Autos\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de inventario no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    let tiene = |nombre: &str| esquema.dimensiones.iter().any(|d| d == nombre);
    if !tiene(artus::INDICADOR_DE_EXISTENCIA) && !esquema.indicadores.iter().any(|i| i == artus::INDICADOR_DE_EXISTENCIA)
    {
        return Err(format!("al cubo de inventario le falta \"{}\"", artus::INDICADOR_DE_EXISTENCIA));
    }
    let tiene_fin_op = tiene(artus::DIMENSION_DE_FIN_DE_OP);
    let tiene_entrada = tiene(artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO);
    let forzada = forzada_desde_env(env::var("RUTA_INVENTARIO").ok().as_deref(), tiene_fin_op, tiene_entrada)?;
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let ruta_de = |dms: &str| ruta_del_servidor(dms, tiene_fin_op, forzada);
    let con_entrada = dms_de.values().any(|dms| ruta_de(dms.as_str()) == Ruta::FechaEntradaInv);

    let mut observados: Vec<ServidorObservado> = Vec::new();
    if tiene_fin_op {
        let filas = leer_filas_de_inventario(
            http,
            cliente,
            &token,
            esquema.clave,
            &dimension,
            artus::DIMENSION_DE_FIN_DE_OP,
            tiene(artus::DIMENSION_DE_SUCURSAL),
            hoy,
        )
        .await?;
        let mut de_fin_op = observar(&filas, &dms_de);
        de_fin_op.retain(|servidor| ruta_de(servidor.dms.as_str()) == Ruta::FechaFinOp);
        observados.extend(de_fin_op);
    }
    if tiene_entrada && (!tiene_fin_op || con_entrada) {
        let filas = leer_filas_de_inventario(
            http,
            cliente,
            &token,
            esquema.clave,
            &dimension,
            artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO,
            false,
            hoy,
        )
        .await?;
        let mut de_entrada = observar(&filas, &dms_de);
        de_entrada.retain(|servidor| ruta_de(servidor.dms.as_str()) == Ruta::FechaEntradaInv);
        observados.extend(de_entrada);
    }
    let sin_informacion = servidores_sin_informacion(&observados, &dms_de);

    // El día hábil anterior es el del calendario, igual que en Objetivos: no se recorre según el movimiento (con un solo
    // servidor, su propia última fecha terminaba contando como «día hábil anterior»).
    println!("  Día hábil anterior: {fecha_esperada}");

    // La programación de medianoche solo la usa la ruta A.
    let con_fin_op: Vec<&str> = observados
        .iter()
        .filter(|servidor| ruta_de(servidor.dms.as_str()) == Ruta::FechaFinOp)
        .map(|servidor| servidor.servidor.as_str())
        .collect();
    let programacion = if con_fin_op.is_empty() {
        BTreeMap::new()
    } else {
        programacion_de_medianoche(http, backend, &cliente.identificador, &con_fin_op).await
    };

    let mut veredicto = informacion_actualizada(&observados, &sin_informacion, fecha_esperada, hoy, &programacion, |_, dms| {
        ruta_de(dms)
    });
    redactar_notas_con_claude(&mut veredicto).await;

    let (n_fin_op, n_entrada) = veredicto
        .dms
        .iter()
        .flat_map(|dms| dms.servidores.iter())
        .fold((0usize, 0usize), |(a, b), servidor| match servidor.ruta {
            Ruta::FechaFinOp => (a + 1, b),
            Ruta::FechaEntradaInv => (a, b + 1),
        });
    println!("  Rutas: FechaFinOP para {n_fin_op} servidores; Fecha Entrada Inventario para {n_entrada}.");
    println!("    Información actualizada (indicador Uds Existencia):");
    for dms in &veredicto.dms {
        println!("      DMS {} -> {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            match servidor.calificacion {
                Some(nota) => println!("        - {} [{}]: {nota:.0}", servidor.servidor, servidor.ruta.campo()),
                None => println!(
                    "        - {} [{}]: sin movimientos en el mes en curso -> no se califica",
                    servidor.servidor,
                    servidor.ruta.campo()
                ),
            }
            if let Some(texto) = &servidor.nota {
                println!("            {texto}");
            }
        }
    }
    println!("    Calificación: {:.2} / 10 · {}", Nota(veredicto.calificacion), veredicto.motivo);

    let criterio =
        con_tiempo(salida::criterio_de_informacion_de_inventario(&veredicto), inicio.elapsed().as_millis());

    let mut criterios = vec![criterio];
    let mut leido_por_formato = Vec::new();
    match criterio_de_formato_de_inventario(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &dms_de,
        &esquema.nombres_de_dimensiones,
    )
    .await
    {
        Ok((formato, leido)) => {
            criterios.push(formato);
            leido_por_formato = leido;
        }
        Err(error) => println!("  Formato de datos (Inventario Autos): {error}"),
    }
    match criterio_de_homologacion_de_inventario(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.dimensiones,
        &dms_de,
    )
    .await
    {
        Ok(homologacion_criterio) => criterios.push(homologacion_criterio),
        Err(error) => println!("  Homologación (Inventario Autos): {error}"),
    }
    match criterio_de_duplicados_de_inventario(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.dimensiones,
        &dms_de,
    )
    .await
    {
        Ok(duplicados_criterio) => criterios.push(duplicados_criterio),
        Err(error) => println!("  Información duplicada (Inventario Autos): {error}"),
    }
    let ruta_de_servidor =
        |servidor: &str| ruta_de(inventario_autos::nulos::dms_de_servidor(&dms_de, servidor).as_str());
    match criterio_de_nulos_de_inventario(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.dimensiones,
        &esquema.nombres_de_dimensiones,
        &dms_de,
        &ruta_de_servidor,
        &leido_por_formato,
    )
    .await
    {
        Ok(nulos_criterio) => criterios.push(nulos_criterio),
        Err(error) => println!("  Nulos (Inventario Autos): {error}"),
    }
    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    let cubo = salida::cubo("Inventario Autos", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo =
        salida::guardar_en(&salida::CARPETA_DE_INVENTARIO_AUTOS, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Evalúa el cubo «Inventario Refacciones» de un cliente. Por ahora solo tiene conectado el criterio de homologación
/// (Compañía y Sucursal llenas); los demás se irán agregando.
async fn evaluar_inventario_refacciones(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_INVENTARIO_REFACCIONES) {
        println!("  No tiene el cubo \"Inventario Refacciones\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Inventario Refacciones:");
    let Some(esquema) = artus::esquema_del_cubo(
        http,
        &cliente.direccion_api,
        &token,
        artus::SLUG_DEL_CUBO_DE_INVENTARIO_REFACCIONES,
    )
    .await?
    else {
        return Err("el catálogo trae \"Inventario Refacciones\" pero el esquema no responde con el cubo".into());
    };
    if inventario_refacciones::numero_de_refaccion(&esquema.nombres_de_dimensiones).is_none() {
        println!("  Inventario Refacciones: el cubo no trae campo de número de refacción; no se evalúa.");
        return Ok(());
    }
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Inventario Refacciones no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    let indicador = artus::INDICADOR_DE_EXISTENCIA_DE_REFACCIONES;
    if !esquema.indicadores.iter().any(|i| i == indicador) && !esquema.dimensiones.iter().any(|d| d == indicador) {
        return Err(format!(
            "al cubo de Inventario Refacciones le falta el indicador \"{indicador}\" (indicadores: {})",
            esquema.indicadores.join(", ")
        ));
    }
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;

    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();
    match criterio_de_homologacion_de_refacciones(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.dimensiones,
        &dms_de,
    )
    .await
    {
        Ok(criterio) => criterios.push(criterio),
        Err(error) => println!("  Homologación (Inventario Refacciones): {error}"),
    }
    // Formato de datos se lee antes que Nulls porque lo que detecta también baja Nulls; en el archivo van como siempre.
    let formato = criterio_de_formato_de_refacciones(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.nombres_de_dimensiones,
        &dms_de,
    )
    .await;
    let (formato, leido_por_formato, formato_completo) = match formato {
        Ok((criterio, leido, completo)) => (Some(criterio), leido, completo),
        Err(error) => {
            println!("  Formato de datos (Inventario Refacciones): {error}");
            (None, Vec::new(), false)
        }
    };
    match criterio_de_nulos_de_refacciones(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &esquema.nombres_de_dimensiones,
        &dms_de,
        &leido_por_formato,
        formato_completo,
    )
    .await
    {
        Ok(criterio) => criterios.push(criterio),
        Err(error) => println!("  Nulos (Inventario Refacciones): {error}"),
    }
    criterios.extend(formato);
    // Información actualizada: la última fecha de Fecha Última Venta, Fecha Última Compra y Fecha Alta Refacción por
    // servidor. Basta con que uno de los tres esté al día (ver inventario_refacciones::informacion_actualizada).
    let campos_de_fecha: Vec<&str> =
        inventario_refacciones::informacion_actualizada::CAMPOS.iter().map(|(slug, _)| *slug).collect();
    let faltan_fechas = artus::dimensiones_que_faltan(&campos_de_fecha, &esquema.dimensiones);
    if !faltan_fechas.is_empty() {
        println!("  Información actualizada (Inventario Refacciones): el cubo no trae {}.", faltan_fechas.join(", "));
    } else {
        match leer_fechas_de_refacciones(http, &cliente.direccion_api, &token, esquema.clave, &dimension, hoy).await {
            Ok((por_campo, completa)) => {
                let fechas_con_movimiento: BTreeSet<NaiveDate> = por_campo
                    .iter()
                    .flat_map(|(_, filas)| filas.iter())
                    .filter_map(|fila| calendario::leer_fecha(&fila.fecha))
                    .collect();
                let fecha_efectiva =
                    calendario::ajustar_fecha_esperada_por_movimiento(fecha_esperada, hoy, &fechas_con_movimiento);
                let (servidores, sin_informacion) =
                    inventario_refacciones::informacion_actualizada::fechas_por_servidor(&por_campo, &dms_de);
                let veredicto = inventario_refacciones::informacion_actualizada::informacion_actualizada(
                    &servidores,
                    &sin_informacion,
                    fecha_efectiva,
                    hoy,
                );
                println!(
                    "  Información actualizada (Inventario Refacciones, fecha esperada {fecha_efectiva}): {:.2} / 10 · {}",
                    Nota(veredicto.calificacion), veredicto.motivo
                );
                for dms in &veredicto.dms {
                    println!("      DMS {} -> {}", dms.dms, nota_o_sin_nota(dms.calificacion));
                    for servidor in &dms.servidores {
                        match servidor.calificacion {
                            Some(nota) => println!("        - {}: {nota:.0}", servidor.servidor),
                            None => println!("        - {}: sin movimientos en el mes en curso -> no se califica", servidor.servidor),
                        }
                        if !servidor.nota.is_empty() {
                            println!("            {}", servidor.nota);
                        }
                    }
                }
                let mut criterio = salida::criterio_de_informacion_de_refacciones(&veredicto);
                if !completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "información actualizada");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Información actualizada (Inventario Refacciones): {error}"),
        }
    }

    // Prefijos en dimensiones claves: solo la dimensión Refacción, con la regla de Venta Autos.
    if !evaluar_prefijos_activo() {
        // Prefijos apagados.
    } else if !artus::dimensiones_que_faltan(&[inventario_refacciones::prefijos_claves::DIMENSION], &esquema.dimensiones).is_empty() {
        println!("  Prefijos (Inventario Refacciones): el cubo no trae la dimensión refaccion.");
    } else {
        let formato = venta_autos::prefijos_claves::formato_de_cliente(&cliente.identificador);
        match inventario_refacciones::prefijos_claves::leer(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            &dimension,
            calendario::inicio_del_periodo(hoy),
            calendario::fin_del_periodo(hoy),
            &cliente.identificador,
            formato,
        )
        .await
        {
            Ok(datos) => {
                let veredicto = inventario_refacciones::prefijos_claves::prefijos_de_refacciones(&datos, formato, &dms_de);
                println!(
                    "  Prefijos en claves (Inventario Refacciones): {} · {}",
                    match veredicto.calificacion {
                        Some(n) => format!("{n:.2} / 10"),
                        None => "sin nota".to_string(),
                    },
                    veredicto.motivo
                );
                if !datos.sin_ubicar.is_empty() {
                    println!(
                        "  Aviso: {} nombres de refacciones no se encontraron en el catálogo (ej.: {}).",
                        datos.sin_ubicar.len(),
                        datos.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
                    );
                }
                let mut criterio = salida::criterio_de_prefijos_de_refacciones(&veredicto);
                if !datos.completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "prefijos");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Prefijos (Inventario Refacciones): {error}"),
        }
    }

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    let cubo = salida::cubo("Inventario Refacciones", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo =
        salida::guardar_en(&salida::CARPETA_DE_INVENTARIO_REFACCIONES, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Evalúa el cubo «Objetivos Autos» de un cliente. Por ahora solo tiene conectada la homologación (ver
/// `objetivo_autos::homologacion`): Compañía y Sucursal llenas, y Tipo de venta solo Flotilla o Menudeo.
async fn evaluar_objetivo_autos(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_OBJETIVO_AUTOS) {
        println!("  No tiene el cubo \"Objetivos Autos\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Objetivos Autos:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_OBJETIVO_AUTOS).await?
    else {
        return Err("el catálogo trae \"Objetivos Autos\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Objetivos Autos no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    // Primero las dimensiones del cubo de ESTE cliente: `dimensiones_que_faltan` traduce «companias» a «compania» o
    // «razon-social» con ellas; si no, usa las del cliente anterior (o ninguna en el primero).
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    // Lo que el cliente no trae (p. ej. Tipo de venta) se ignora: no se lee ni se califica, y el examen se reescala a 10.
    let presentes = objetivo_autos::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    let indicador = artus::INDICADOR_DE_OBJETIVO_UDS;
    if !esquema.indicadores.iter().any(|i| i == indicador) && !esquema.dimensiones.iter().any(|d| d == indicador) {
        return Err(format!("al cubo de Objetivos Autos le falta el indicador \"{indicador}\""));
    }
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    // Todo lo que piden los criterios se lee una sola vez del mes; de esa lectura salen FechaFinOP, homologación,
    // Nulls y Formato (el almacén se conserva hasta el final para que la base temporal siga existiendo).
    let por_leer = objetivo_autos::nulos::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let _almacen = activar_lectura_unica_del_mes(
        http,
        cliente,
        &token,
        &esquema,
        &dimension,
        indicador,
        &por_leer,
        &objetivo_autos::homologacion::DIMENSIONES,
        desde_mes,
        hasta_mes,
        "Objetivos Autos",
    )
    .await;

    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();
    if let Some(criterio) = criterio_del_diagrama(
        http,
        backend,
        cliente,
        &token,
        "Objetivos Autos",
        esquema.clave,
        esquema.dimensiones.iter().any(|d| d == artus::DIMENSION_DE_FIN_DE_OP),
        indicador,
        &dimension,
        &dms_de,
        hoy,
        fecha_esperada,
    )
    .await
    {
        criterios.push(criterio);
    }
    if !presentes.faltantes().is_empty() {
        println!(
            "  Homologación (Objetivos Autos): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.",
            presentes.faltantes().join(", ")
        );
    }
    let lectura_de_homologacion = if presentes.alguna() {
        let _lectura = traza::paso("Criterio Homologación · lectura de Artus");
        Some(
            objetivo_autos::homologacion::filas(
                http,
                &cliente.direccion_api,
                &token,
                esquema.clave,
                &dimension,
                presentes,
                calendario::inicio_del_periodo(hoy),
                calendario::fin_del_periodo(hoy),
            )
            .await,
        )
    } else {
        None
    };
    match lectura_de_homologacion {
        None => {}
        Some(Ok((filas, completa))) => {
            let _calculo = traza::paso("Criterio Homologación · cálculo");
            let veredicto = objetivo_autos::homologacion::homologacion_con(&filas, &dms_de, presentes);
            println!(
                "  Homologación (Objetivos Autos, {} filas): {}",
                filas.len(),
                nota_o_sin_nota(veredicto.calificacion)
            );
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.motivo);
                }
                for servidor in &dms.servidores {
                    println!(
                        "      - {}: {}",
                        servidor.servidor,
                        nota_o_sin_nota(servidor.examen.as_ref().map(|e| e.calificacion))
                    );
                }
            }
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Some(Err(error)) => println!("  Homologación (Objetivos Autos): {error}"),
    }

    // Nulls o *NA y Formateo de datos default: leen las mismas dimensiones (todas las del cubo menos el servidor y las de
    // tiempo), una sola vez, y las dos calificaciones se arman sobre esa lectura (ver objetivo_autos::nulos y
    // objetivo_autos::formateo_default).
    let peticiones_antes = red::peticiones();
    let mut lectura_de_dimensiones = traza::paso("Criterio Nulls + Formato · lectura de Artus (una petición por dimensión)");
    lectura_de_dimensiones.detalle(format!("{} dimensiones, periodo {desde_mes} → {hasta_mes}", por_leer.len()));
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            artus::INDICADOR_DE_OBJETIVO_UDS,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls/Formateo (Objetivos Autos): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    lectura_de_dimensiones.fin();
    println!(
        "  Objetivos Autos › {} dimensiones leídas de {} ({} peticiones, desde {desde_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );

    let calculo_de_nulos = traza::paso("Criterio Nulls o *NA · cálculo");
    let veredicto_nulos = objetivo_autos::nulos::nulos(&campos, &dms_de);
    calculo_de_nulos.fin();
    println!("  Nulls o *NA (Objetivos Autos): {:.2} / 10 · {}", Nota(veredicto_nulos.calificacion), veredicto_nulos.motivo);
    for dms in &veredicto_nulos.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = objetivo_autos::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    let roles: BTreeMap<String, objetivo_autos::formateo_default::Rol> = por_leer
        .iter()
        .map(|(slug, nombre)| (nombre.clone(), objetivo_autos::formateo_default::rol_de(slug, nombre)))
        .collect();
    let calculo_de_formato = traza::paso("Criterio Formato de datos · cálculo");
    let veredicto_formato = objetivo_autos::formateo_default::formateo(&campos, &roles, &dms_de);
    calculo_de_formato.fin();
    println!(
        "  Formateo de datos (Objetivos Autos): {:.2} / 10 · {}",
        Nota(veredicto_formato.calificacion), veredicto_formato.motivo
    );
    for dms in &veredicto_formato.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_formato = salida::criterio_de_nulls(&veredicto_formato);
    criterio_formato.criterio = "Formato de datos".to_string();
    criterio_formato.regla = objetivo_autos::formateo_default::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_formato, "formateo de datos");
    }
    criterios.push(criterio_formato);

    // Información duplicada: el cubo no trae VIN ni Unidades Vendidas, así que no aplica (ver objetivo_autos::informacion_duplicada).
    println!("  Información duplicada (Objetivos Autos): no aplica; {}.", objetivo_autos::informacion_duplicada::MOTIVO);
    criterios.push(salida::criterio_no_aplica(
        "Información duplicada",
        objetivo_autos::informacion_duplicada::REGLA_TEXTO,
        objetivo_autos::informacion_duplicada::MOTIVO,
    ));

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    // El nombre del cubo es el que usa el frontend para contar los cubos que se califican («Objetivos Autos», en plural).
    lectura::desactivar_base();
    let cubo = salida::cubo("Objetivos Autos", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_OBJETIVO_AUTOS, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Una sola lectura del mes a Artus con todas las dimensiones que usan los criterios del cubo (servidor, las de
/// homologación y todas las de Nulls/Formato, FechaFinOP incluida) y se deja en la base temporal: de ahí salen todos los
/// criterios, así que ningún dato se pide dos veces. Si la extracción falla, cada criterio consulta a Artus por su cuenta.
#[allow(clippy::too_many_arguments)]
async fn activar_lectura_unica_del_mes(
    http: &Client,
    cliente: &Credenciales,
    token: &str,
    esquema: &artus::EsquemaDelCubo,
    dimension_de_servidor: &str,
    indicador: &str,
    por_leer: &[(String, String)],
    de_homologacion: &[&str],
    desde: NaiveDate,
    hasta: NaiveDate,
    nombre_del_cubo: &str,
) -> Option<AlmacenTemporal> {
    lectura::desactivar_base();
    let mut ancha: Vec<String> = Vec::new();
    let mut agregar = |slug: &str| {
        let en_cubo = artus::slug_en_cubo(slug);
        if esquema.dimensiones.contains(&en_cubo) && !ancha.contains(&en_cubo) {
            ancha.push(en_cubo);
        }
    };
    agregar(dimension_de_servidor);
    for slug in de_homologacion {
        agregar(slug);
    }
    for (slug, _) in por_leer {
        agregar(slug);
    }
    agregar(artus::DIMENSION_DE_FIN_DE_OP);
    let almacen = match AlmacenTemporal::crear(&cliente.identificador, &nombre_del_cubo.replace(' ', "")) {
        Ok(almacen) => almacen,
        Err(error) => {
            println!("  Aviso: no se pudo crear la BD temporal ({error}); cada criterio consulta a Artus.");
            return None;
        }
    };
    let t = std::time::Instant::now();
    let antes = red::peticiones();
    match lectura::extraer_base(http, &cliente.direccion_api, token, esquema.clave, &ancha, &[indicador], desde, hasta).await {
        Ok(extraccion) => {
            let completa = extraccion.completa;
            let filas = extraccion.filas.len();
            match lectura::activar_base(extraccion, almacen.ruta()) {
                Ok(_) => println!(
                    "  Lectura única del mes ({nombre_del_cubo}): {filas} filas × {} dimensiones, {desde} → {hasta}, en {} ms ({} req){}; los criterios salen de la BD temporal.",
                    ancha.len(),
                    t.elapsed().as_millis(),
                    red::peticiones().saturating_sub(antes),
                    if completa { "" } else { " · INCOMPLETA (tope de Artus)" }
                ),
                Err(error) => println!("  Aviso: no se pudo guardar la lectura única ({error}); cada criterio consulta a Artus."),
            }
        }
        Err(error) => println!("  Aviso: falló la lectura única del mes ({error}); cada criterio consulta a Artus."),
    }
    Some(almacen)
}

/// «Información actualizada» de **Objetivos Autos y Objetivos Servicio**, con la regla del diagrama por DMS. SIA, QUITER e
/// INTEGRAL, y los cubos sin `fec-finop`, se miden con la Fecha Entrada Inventario del cubo Inventario Autos (ruta B); los
/// demás con la FechaFinOP del propio cubo (ruta A: hoy, o el día hábil anterior si el servidor corre antes de medianoche).
/// El día hábil anterior es el del calendario. Un servidor sin la fecha de su ruta queda «SIN DATO», sin nota.
#[allow(clippy::too_many_arguments)]
async fn criterio_del_diagrama(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    token: &str,
    nombre_del_cubo: &str,
    clave_del_cubo: i64,
    tiene_fin_op: bool,
    indicador: &str,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Option<CriterioDelArchivo> {
    use inventario_autos::informacion_actualizada::{
        FilaDeInventario, Ruta, SinInformacion, informacion_actualizada, observar, ruta_del_servidor,
    };

    let peticiones_antes = red::peticiones();
    let lectura_de_fin_op = traza::paso("Criterio Información actualizada · lectura de Artus");
    // Sin `fec-finop` solo se leen los servidores del cubo: su fecha sale del inventario.
    let filas_del_cubo: Result<Vec<FilaDeInventario>, String> = if tiene_fin_op {
        informacion_fin_op::leer(http, &cliente.direccion_api, token, clave_del_cubo, indicador, dimension_de_servidor, hoy)
            .await
            .map(|(filas, completa)| {
                avisar_si_incompleta("FechaFinOP", completa);
                filas
                    .into_iter()
                    .map(|fila| FilaDeInventario { servidor: fila.servidor, sucursal: None, fecha: fila.fecha, unidades: 1.0 })
                    .collect()
            })
    } else {
        lectura::leer_completa_con_indicador(
            http,
            &cliente.direccion_api,
            token,
            clave_del_cubo,
            indicador,
            &[dimension_de_servidor],
            calendario::inicio_de_la_revision(hoy),
            hoy,
        )
        .await
        .map(|lectura| {
            lectura
                .filas
                .iter()
                .filter_map(|fila| {
                    Some(FilaDeInventario {
                        servidor: fila.valores.first()?.clone()?,
                        sucursal: None,
                        // Solo para que el servidor aparezca; sin `fec-finop` nunca se califica con esta fecha.
                        fecha: calendario::formato_iso(hoy),
                        unidades: 1.0,
                    })
                })
                .collect()
        })
    };
    let filas_del_cubo = match filas_del_cubo {
        Ok(filas) => filas,
        Err(error) => {
            println!("  Información actualizada ({nombre_del_cubo}): no se pudo leer: {error}");
            return None;
        }
    };
    // Todos los servidores que trae el cubo, tengan o no una fecha válida.
    let todos: Vec<SinInformacion> = {
        let marcas: Vec<FilaDeInventario> = filas_del_cubo
            .iter()
            .map(|fila| FilaDeInventario { fecha: calendario::formato_iso(hoy), ..fila.clone() })
            .collect();
        observar(&marcas, dms_de).into_iter().map(|s| SinInformacion { servidor: s.servidor, dms: s.dms }).collect()
    };
    let ruta_por_dms = |dms: &str| ruta_del_servidor(dms, tiene_fin_op, None);
    let por_inventario: BTreeSet<String> = todos
        .iter()
        .filter(|s| ruta_por_dms(&s.dms) == Ruta::FechaEntradaInv)
        .map(|s| backend::normalizar(&s.servidor))
        .collect();

    // Ruta A: las FechaFinOP hasta hoy; las posteriores (cierres de mes) no cuentan.
    let de_fin_op: Vec<FilaDeInventario> = filas_del_cubo
        .iter()
        .filter(|fila| {
            !por_inventario.contains(&backend::normalizar(&fila.servidor))
                && calendario::leer_fecha(&fila.fecha).is_some_and(|fecha| fecha <= hoy)
        })
        .cloned()
        .collect();
    let mut observados = if tiene_fin_op { observar(&de_fin_op, dms_de) } else { Vec::new() };

    // Ruta B: las fechas de inventario solo se piden si hay servidores que las usan.
    if !por_inventario.is_empty() {
        match entradas_de_inventario(http, cliente, token, hoy).await {
            Ok(filas) => {
                // El nombre se toma como lo escribe este cubo, no como lo escribe el de inventario.
                let nombres: BTreeMap<String, &str> =
                    todos.iter().map(|s| (backend::normalizar(&s.servidor), s.servidor.as_str())).collect();
                let propias: Vec<FilaDeInventario> = filas
                    .into_iter()
                    .filter_map(|mut fila| {
                        let clave = backend::normalizar(&fila.servidor);
                        if !por_inventario.contains(&clave) {
                            return None;
                        }
                        fila.servidor = nombres.get(&clave)?.to_string();
                        Some(fila)
                    })
                    .collect();
                observados.extend(observar(&propias, dms_de));
            }
            Err(error) => {
                println!("  Información actualizada ({nombre_del_cubo}): sin Fecha Entrada Inventario: {error}");
                return None;
            }
        }
    }
    lectura_de_fin_op.fin();
    let con_dato: BTreeSet<String> = observados.iter().map(|s| s.servidor.clone()).collect();
    let sin_dato: Vec<SinInformacion> = todos.into_iter().filter(|s| !con_dato.contains(&s.servidor)).collect();

    let con_fin_op: Vec<&str> = observados
        .iter()
        .filter(|s| !por_inventario.contains(&backend::normalizar(&s.servidor)))
        .map(|s| s.servidor.as_str())
        .collect();
    let programacion = if con_fin_op.is_empty() {
        BTreeMap::new()
    } else {
        programacion_de_medianoche(http, backend, &cliente.identificador, &con_fin_op).await
    };

    let _calculo_de_fin_op = traza::paso("Criterio Información actualizada · cálculo");
    let mut veredicto =
        informacion_actualizada(&observados, &sin_dato, fecha_esperada, hoy, &programacion, |servidor, _| {
            if por_inventario.contains(&backend::normalizar(servidor)) { Ruta::FechaEntradaInv } else { Ruta::FechaFinOp }
        });
    for servidor in veredicto.dms.iter_mut().flat_map(|dms| dms.servidores.iter_mut()) {
        if servidor.calificacion.is_none() {
            servidor.nota = Some(format!("SIN DATO: no tiene {} que evaluar; no se califica.", servidor.ruta.campo()));
        }
    }
    veredicto.motivo =
        veredicto.motivo.replace("sin movimientos en el mes en curso no se califican", "SIN DATO no se califican");
    println!(
        "  Información actualizada ({nombre_del_cubo}, {} peticiones): {} · {}",
        red::peticiones() - peticiones_antes,
        Nota(veredicto.calificacion),
        veredicto.motivo
    );
    println!("    | Servidor | DMS | Campo usado | Fecha evaluada | Resultado | Regla aplicada |");
    for dms in &veredicto.dms {
        for servidor in &dms.servidores {
            let resultado = match (servidor.ruta, servidor.calificacion) {
                (_, None) => "SIN DATO".to_string(),
                (Ruta::FechaEntradaInv, Some(nota)) => format!("OK = {nota:.0}"),
                (Ruta::FechaFinOp, Some(nota)) if nota >= 10.0 => "OK".to_string(),
                (Ruta::FechaFinOp, Some(_)) => "MAL".to_string(),
            };
            println!(
                "    | {} | {} | {} | {} | {resultado} | {} |",
                servidor.servidor,
                dms.dms,
                servidor.ruta.campo(),
                servidor.ultimo_dia.map(calendario::formato_dia).unwrap_or_else(|| "-".to_string()),
                servidor.escalon.map(|escalon| escalon.descripcion_corta()).unwrap_or("-"),
            );
        }
    }
    Some(salida::criterio_de_informacion_por_diagrama(&veredicto))
}

/// Las filas de Fecha Entrada Inventario del cubo «Inventario Autos» del cliente (existencia distinta de 0).
async fn entradas_de_inventario(
    http: &Client,
    cliente: &Credenciales,
    token: &str,
    hoy: NaiveDate,
) -> Result<Vec<inventario_autos::informacion_actualizada::FilaDeInventario>, String> {
    let esquema = artus::esquema_del_cubo(http, &cliente.direccion_api, token, artus::SLUG_DEL_CUBO_DE_INVENTARIO)
        .await?
        .ok_or("el cliente no tiene el cubo \"Inventario Autos\"")?;
    let dimension = esquema.dimension_de_servidor().ok_or("el cubo de inventario no tiene dimensión de servidor")?.to_string();
    if !esquema.dimensiones.iter().any(|d| d == artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO) {
        return Err(format!("el cubo de inventario no trae {}", artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO));
    }
    leer_filas_de_inventario(
        http,
        cliente,
        token,
        esquema.clave,
        &dimension,
        artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO,
        false,
        hoy,
    )
    .await
}

/// «Información actualizada» de un cubo de Objetivos o de Lealtad Predictivo: la FechaFinOP (`fec-finop`) de cada servidor
/// debe ser la del día actual (ver `informacion_fin_op`). Lee de Artus con las credenciales del cliente. `None` si el cubo
/// no trae `fec-finop` o la lectura falla: se avisa y el criterio no se manda.
#[allow(clippy::too_many_arguments)]
async fn criterio_de_fin_op(
    http: &Client,
    cliente: &Credenciales,
    token: &str,
    nombre_del_cubo: &str,
    clave_del_cubo: i64,
    tiene_fin_op: bool,
    indicador: &str,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
    hoy: NaiveDate,
) -> Option<CriterioDelArchivo> {
    if !tiene_fin_op {
        println!(
            "  Información actualizada ({nombre_del_cubo}): el cubo no trae {}; no se califica.",
            artus::DIMENSION_DE_FIN_DE_OP
        );
        return None;
    }
    let peticiones_antes = red::peticiones();
    let lectura_de_fin_op = traza::paso("Criterio Información actualizada (FechaFinOP) · lectura de Artus");
    let (filas, completa) = match informacion_fin_op::leer(
        http,
        &cliente.direccion_api,
        token,
        clave_del_cubo,
        indicador,
        dimension_de_servidor,
        hoy,
    )
    .await
    {
        Ok(lectura) => lectura,
        Err(error) => {
            println!("  Información actualizada ({nombre_del_cubo}): no se pudo leer FechaFinOP: {error}");
            return None;
        }
    };
    lectura_de_fin_op.fin();
    avisar_si_incompleta("FechaFinOP", completa);
    let _calculo_de_fin_op = traza::paso("Criterio Información actualizada (FechaFinOP) · cálculo");
    let veredicto = informacion_fin_op::informacion_actualizada(&filas, dms_de, hoy);
    println!(
        "  Información actualizada ({nombre_del_cubo}, FechaFinOP, {} filas, {} peticiones): {} · {}",
        filas.len(),
        red::peticiones() - peticiones_antes,
        nota_o_sin_nota(veredicto.calificacion),
        veredicto.motivo
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.0} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
    let mut criterio = salida::criterio_de_informacion_de_fin_op(&veredicto);
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "FechaFinOP");
    }
    Some(criterio)
}

/// Evalúa el cubo «Objetivos Servicio» de un cliente: Información actualizada (FechaFinOP de hoy), Homologación
/// (Compañía y Sucursal llenas), Nulls o *NA y Formato de datos sobre todas las dimensiones de texto, e Información
/// duplicada como «No aplica» (ver `objetivo_servicios`).
async fn evaluar_objetivo_servicio(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_OBJETIVO_SERVICIO) {
        println!("  No tiene el cubo \"Objetivos Servicio\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Objetivos Servicio:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_OBJETIVO_SERVICIO).await?
    else {
        return Err("el catálogo trae \"Objetivos Servicio\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Objetivos Servicio no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    // Lo que el cliente no trae (p. ej. Sucursal) se ignora: no se lee ni se califica, y el examen vale los 10 puntos.
    let presentes = objetivo_servicios::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    if !presentes.faltantes().is_empty() {
        println!("  Homologación (Objetivos Servicio): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.", presentes.faltantes().join(", "));
    }
    let indicador = artus::INDICADOR_DE_OBJETIVO_SERVICIO;
    if !esquema.indicadores.iter().any(|i| i == indicador) && !esquema.dimensiones.iter().any(|d| d == indicador) {
        return Err(format!("al cubo de Objetivos Servicio le falta el indicador \"{indicador}\""));
    }
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    // Todo lo que piden los criterios se lee una sola vez del mes; de esa lectura salen FechaFinOP, homologación,
    // Nulls y Formato (el almacén se conserva hasta el final para que la base temporal siga existiendo).
    let por_leer = objetivo_servicios::nulos::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let _almacen = activar_lectura_unica_del_mes(
        http,
        cliente,
        &token,
        &esquema,
        &dimension,
        artus::INDICADOR_DE_OBJETIVO_SERVICIO,
        &por_leer,
        &objetivo_servicios::homologacion::DIMENSIONES,
        desde_mes,
        hasta_mes,
        "Objetivos Servicio",
    )
    .await;

    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();
    if let Some(criterio) = criterio_del_diagrama(
        http,
        backend,
        cliente,
        &token,
        "Objetivos Servicio",
        esquema.clave,
        esquema.dimensiones.iter().any(|d| d == artus::DIMENSION_DE_FIN_DE_OP),
        indicador,
        &dimension,
        &dms_de,
        hoy,
        fecha_esperada,
    )
    .await
    {
        criterios.push(criterio);
    }
    let lectura_de_homologacion = {
        let _lectura = traza::paso("Criterio Homologación · lectura de Artus");
        objetivo_servicios::homologacion::filas(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            &dimension,
            presentes,
            desde_mes,
            hasta_mes,
        )
        .await
    };
    match lectura_de_homologacion {
        Ok((filas, completa)) => {
            let _calculo = traza::paso("Criterio Homologación · cálculo");
            let veredicto = objetivo_servicios::homologacion::homologacion_de("Objetivos Servicio", &filas, &dms_de, presentes);
            println!(
                "  Homologación (Objetivos Servicio, {} filas): {}",
                filas.len(),
                nota_o_sin_nota(veredicto.calificacion)
            );
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.motivo);
                }
                for servidor in &dms.servidores {
                    println!(
                        "      - {}: {}",
                        servidor.servidor,
                        nota_o_sin_nota(servidor.examen.as_ref().map(|e| e.calificacion))
                    );
                }
            }
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            criterio.regla = objetivo_servicios::homologacion::REGLA_TEXTO.to_string();
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Err(error) => println!("  Homologación (Objetivos Servicio): {error}"),
    }

    // Nulls o *NA y Formateo de datos default: leen las mismas dimensiones (todas las del cubo menos el servidor y las de
    // tiempo), una sola vez, y las dos calificaciones se arman sobre esa lectura (ver objetivo_servicios::nulos y
    // objetivo_servicios::formateo_default).
    let peticiones_antes = red::peticiones();
    let mut lectura_de_dimensiones = traza::paso("Criterio Nulls + Formato · lectura de Artus (una petición por dimensión)");
    lectura_de_dimensiones.detalle(format!("{} dimensiones, periodo {desde_mes} → {hasta_mes}", por_leer.len()));
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            artus::INDICADOR_DE_OBJETIVO_SERVICIO,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls/Formateo (Objetivos Servicio): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    lectura_de_dimensiones.fin();
    println!(
        "  Objetivos Servicio › {} dimensiones leídas de {} ({} peticiones, desde {desde_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );

    let calculo_de_nulos = traza::paso("Criterio Nulls o *NA · cálculo");
    let veredicto_nulos = objetivo_servicios::nulos::nulos(&campos, &dms_de);
    calculo_de_nulos.fin();
    println!("  Nulls o *NA (Objetivos Servicio): {:.2} / 10 · {}", Nota(veredicto_nulos.calificacion), veredicto_nulos.motivo);
    for dms in &veredicto_nulos.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = objetivo_servicios::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    let roles: BTreeMap<String, objetivo_servicios::formateo_default::Rol> = por_leer
        .iter()
        .map(|(slug, nombre)| (nombre.clone(), objetivo_servicios::formateo_default::rol_de(slug, nombre)))
        .collect();
    let calculo_de_formato = traza::paso("Criterio Formato de datos · cálculo");
    let veredicto_formato = objetivo_servicios::formateo_default::formateo(&campos, &roles, &dms_de);
    calculo_de_formato.fin();
    println!(
        "  Formateo de datos (Objetivos Servicio): {:.2} / 10 · {}",
        Nota(veredicto_formato.calificacion), veredicto_formato.motivo
    );
    for dms in &veredicto_formato.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_formato = salida::criterio_de_nulls(&veredicto_formato);
    criterio_formato.criterio = "Formato de datos".to_string();
    criterio_formato.regla = objetivo_servicios::formateo_default::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_formato, "formateo de datos");
    }
    criterios.push(criterio_formato);

    // Información duplicada: el cubo no trae VIN ni Unidades Vendidas, así que no aplica (ver objetivo_servicios::informacion_duplicada).
    println!("  Información duplicada (Objetivos Servicio): no aplica; {}.", objetivo_servicios::informacion_duplicada::MOTIVO);
    criterios.push(salida::criterio_no_aplica(
        "Información duplicada",
        objetivo_servicios::informacion_duplicada::REGLA_TEXTO,
        objetivo_servicios::informacion_duplicada::MOTIVO,
    ));

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    // El nombre del cubo es el que usa el frontend para contar los cubos que se califican («Objetivos Servicio»).
    lectura::desactivar_base();
    let cubo = salida::cubo("Objetivos Servicio", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_OBJETIVO_SERVICIO, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Evalúa el cubo «Lealtad Predictivo» de un cliente: Homologación (Compañía y Sucursal llenas), Nulls o *NA (Compañía,
/// Sucursal, Marca Sucursal y Razón Próximo Servicio), Lealtad predictivo (los 4 tipos de razón de próximo servicio) y
/// Prefijos en dimensiones claves (Clientes, como Venta Autos), más Información actualizada (FechaFinOP de hoy).
async fn evaluar_lealtad_predictivo(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_LEALTAD_PREDICTIVO) {
        println!("  No tiene el cubo \"Lealtad Predictivo\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Lealtad Predictivo:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_LEALTAD_PREDICTIVO).await?
    else {
        return Err("el catálogo trae \"Lealtad Predictivo\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Lealtad Predictivo no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    // Lo que el cliente no trae (p. ej. Sucursal) se ignora: no se lee ni se califica, y el examen vale los 10 puntos.
    let presentes = objetivo_servicios::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    if !presentes.faltantes().is_empty() {
        println!("  Homologación (Lealtad Predictivo): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.", presentes.faltantes().join(", "));
    }
    let indicador = artus::INDICADOR_DE_LEALTAD_PREDICTIVO;
    if !esquema.indicadores.iter().any(|i| i == indicador) && !esquema.dimensiones.iter().any(|d| d == indicador) {
        return Err(format!("al cubo de Lealtad Predictivo le falta el indicador \"{indicador}\""));
    }
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    // Una sola lectura del mes: de ella salen FechaFinOP, homologación, Nulls y Formato (el almacén vive hasta el final).
    let por_leer = lealtad_predictivo::nulos::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let _almacen = activar_lectura_unica_del_mes(
        http,
        cliente,
        &token,
        &esquema,
        &dimension,
        indicador,
        &por_leer,
        &objetivo_servicios::homologacion::DIMENSIONES,
        desde_mes,
        hasta_mes,
        "Lealtad Predictivo",
    )
    .await;

    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();

    // Información actualizada: la FechaFinOP de cada servidor debe ser la del día actual.
    if let Some(criterio) = criterio_de_fin_op(
        http,
        cliente,
        &token,
        "Lealtad Predictivo",
        esquema.clave,
        esquema.dimensiones.iter().any(|d| d == artus::DIMENSION_DE_FIN_DE_OP),
        indicador,
        &dimension,
        &dms_de,
        hoy,
    )
    .await
    {
        criterios.push(criterio);
    }

    // Homologación: el examen de Compañía y Sucursal llenas (el mismo de Objetivos Servicio).
    match objetivo_servicios::homologacion::filas_con_indicador(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        indicador,
        &dimension,
        presentes,
        desde_mes,
        hasta_mes,
    )
    .await
    {
        Ok((filas, completa)) => {
            let veredicto = objetivo_servicios::homologacion::homologacion_de("Lealtad Predictivo", &filas, &dms_de, presentes);
            println!(
                "  Homologación (Lealtad Predictivo, {} filas): {}",
                filas.len(),
                nota_o_sin_nota(veredicto.calificacion)
            );
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.motivo);
                }
            }
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            criterio.regla = objetivo_servicios::homologacion::REGLA_TEXTO.to_string();
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Err(error) => println!("  Homologación (Lealtad Predictivo): {error}"),
    }

    // Nulls o *NA: Compañía, Sucursal, Marca Sucursal y Razón Próximo Servicio (las que el cubo trae). La lectura de la
    // razón también sirve a «Lealtad predictivo».
    let peticiones_antes = red::peticiones();
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            indicador,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls (Lealtad Predictivo): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    println!(
        "  Lealtad Predictivo › {} dimensiones leídas de {} ({} peticiones, desde {desde_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );
    if !por_leer.iter().any(|(slug, nombre)| {
        backend::normalizar(slug) == "MARCASUCURSAL" || backend::normalizar(nombre) == "MARCASUCURSAL"
    }) {
        println!("  Aviso: el cubo de Lealtad Predictivo no trae la dimensión Marca Sucursal; no se revisa.");
    }

    let veredicto_nulos = lealtad_predictivo::nulos::nulos(&campos, &dms_de);
    println!("  Nulls o *NA (Lealtad Predictivo): {:.2} / 10 · {}", Nota(veredicto_nulos.calificacion), veredicto_nulos.motivo);
    for dms in &veredicto_nulos.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = lealtad_predictivo::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    // Lealtad predictivo de todos los tipos: los 4 tipos de razón de próximo servicio, sobre la misma lectura de la razón.
    let nombre_de_la_razon = por_leer
        .iter()
        .find(|(slug, _)| slug == lealtad_predictivo::nulos::DIMENSION_DE_RAZON)
        .map(|(_, nombre)| nombre.clone());
    match nombre_de_la_razon.and_then(|nombre| campos.iter().find(|campo| campo.nombre == nombre)) {
        Some(campo_de_la_razon) => {
            let veredicto = lealtad_predictivo::consideraciones_del_modelo::razones(campo_de_la_razon, &dms_de);
            println!("  Lealtad predictivo (los 4 tipos de razón): {}", nota_o_sin_nota(veredicto.calificacion));
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.nota);
                }
            }
            let mut criterio = salida::criterio_de_lealtad_predictivo(&veredicto);
            if !dimensiones_completas {
                salida::marcar_lectura_incompleta(&mut criterio, "lealtad predictivo");
            }
            criterios.push(criterio);
        }
        None => println!(
            "  Lealtad predictivo: el cubo no trae la dimensión {} o no se pudo leer; no se califica.",
            lealtad_predictivo::nulos::DIMENSION_DE_RAZON
        ),
    }

    // Prefijos en dimensiones claves: la dimensión Clientes, con la regla de Venta Autos.
    if !evaluar_prefijos_activo() {
        // Prefijos apagados.
    } else if !artus::dimensiones_que_faltan(&[lealtad_predictivo::prefijos_claves::DIMENSION], &esquema.dimensiones).is_empty() {
        println!("  Prefijos (Lealtad Predictivo): el cubo no trae la dimensión clientes.");
    } else {
        let formato = venta_autos::prefijos_claves::formato_de_cliente(&cliente.identificador);
        match lealtad_predictivo::prefijos_claves::leer(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            &dimension,
            desde_mes,
            hasta_mes,
            &cliente.identificador,
            formato,
        )
        .await
        {
            Ok(datos) => {
                let veredicto = lealtad_predictivo::prefijos_claves::prefijos_de_lealtad(&datos, formato, &dms_de);
                println!(
                    "  Prefijos en claves (Lealtad Predictivo): {} · {}",
                    nota_o_sin_nota(veredicto.calificacion),
                    veredicto.motivo
                );
                if !datos.sin_ubicar.is_empty() {
                    println!(
                        "  Aviso: {} nombres de clientes no se encontraron en el catálogo (ej.: {}).",
                        datos.sin_ubicar.len(),
                        datos.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
                    );
                }
                let mut criterio = salida::criterio_de_prefijos_de_lealtad(&veredicto);
                if !datos.completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "prefijos");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Prefijos (Lealtad Predictivo): {error}"),
        }
    }

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    // El nombre del cubo es el que usa el frontend para contar los cubos que se califican («Lealtad Predictivo»).
    lectura::desactivar_base();
    let cubo = salida::cubo("Lealtad Predictivo", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_LEALTAD_PREDICTIVO, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Evalúa el cubo «CxC» de un cliente: Información actualizada (la Fecha más reciente de cada servidor debe llegar al día
/// hábil anterior), Homologación (Compañía y Sucursal llenas; Área de Negocio con sus 5 valores), Nulls o *NA (incluye
/// Rango Antigüedad), Formato de datos (Fecha Venc = 1900-01-01; Folio, Cliente y Fecha llenos) y Prefijos en dimensiones
/// claves (Clientes, como Venta Autos). Todo se agrupa por servidor (ver `cxc`).
async fn evaluar_cxc(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_CXC) {
        println!("  No tiene el cubo \"CxC\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  CxC:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_CXC).await?
    else {
        return Err("el catálogo trae \"CxC\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de CxC no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    // Lo que el cliente no trae (p. ej. Sucursal) se ignora: no se lee ni se califica, y el examen vale los 10 puntos.
    let presentes = objetivo_servicios::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    if !presentes.faltantes().is_empty() {
        println!("  Homologación (CxC): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.", presentes.faltantes().join(", "));
    }
    let indicador = artus::INDICADOR_DE_CXC;
    if !esquema.indicadores.iter().any(|i| i == indicador) && !esquema.dimensiones.iter().any(|d| d == indicador) {
        return Err(format!("al cubo de CxC le falta el indicador \"{indicador}\""));
    }
    let tiene = |nombre: &str| esquema.dimensiones.iter().any(|d| d == nombre);
    let con_area = tiene(cxc::homologacion::DIMENSION_DE_AREA);
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();

    // Información actualizada: la Fecha más reciente de cada servidor debe llegar al día hábil anterior.
    if !tiene(artus::DIMENSION_DE_FECHA_DE_CXC) {
        println!("  Información actualizada (CxC): el cubo no trae {}; no se califica.", artus::DIMENSION_DE_FECHA_DE_CXC);
    } else {
        match cxc::informacion_actualizada::leer(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            indicador,
            &dimension,
            calendario::inicio_de_la_revision(hoy),
            hoy,
        )
        .await
        {
            Ok((filas, completa)) => {
                avisar_si_incompleta("Fecha", completa);
                let esperada = cxc::informacion_actualizada::fecha_esperada_efectiva(&filas, hoy, fecha_esperada);
                println!("  Fecha esperada efectiva (CxC): {esperada}");
                let veredicto = cxc::informacion_actualizada::informacion_actualizada(&filas, &dms_de, esperada, hoy);
                println!(
                    "  Información actualizada (CxC, Fecha, {} filas): {} · {}",
                    filas.len(),
                    nota_o_sin_nota(veredicto.calificacion),
                    veredicto.motivo
                );
                for dms in &veredicto.dms {
                    println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.calificacion));
                    for servidor in &dms.servidores {
                        println!("      - {}: {:.0} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
                    }
                }
                let mut criterio = salida::criterio_de_informacion_de_fin_op(&veredicto);
                criterio.regla = cxc::informacion_actualizada::REGLA_TEXTO.to_string();
                if !completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "Fecha");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Información actualizada (CxC): no se pudo leer Fecha: {error}"),
        }
    }

    // Homologación: Compañía y Sucursal llenas; Área de Negocio con sus 5 valores (si el cubo la trae).
    if !con_area {
        println!("  Aviso: el cubo de CxC no trae Área de Negocio; la homologación se hace solo con Compañía y Sucursal.");
    }
    match cxc::homologacion::filas(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        indicador,
        &dimension,
        presentes,
        con_area,
        desde_mes,
        hasta_mes,
    )
    .await
    {
        Ok((filas, completa)) => {
            let veredicto = cxc::homologacion::homologacion(&filas, &dms_de, presentes, con_area);
            println!("  Homologación (CxC, {} filas): {}", filas.len(), nota_o_sin_nota(veredicto.calificacion));
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.motivo);
                }
            }
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            criterio.regla = cxc::homologacion::REGLA_TEXTO.to_string();
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Err(error) => println!("  Homologación (CxC): {error}"),
    }

    // Nulls o *NA y Formato de datos: leen las mismas dimensiones (todas las del cubo menos el servidor y las de tiempo),
    // una sola vez; Nulls revisa las que le tocan (ver cxc::nulos) y Formato de datos todas (ver cxc::formateo_default).
    let por_leer = cxc::formateo_default::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let peticiones_antes = red::peticiones();
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            indicador,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                    println!("  Nulls/Formato (CxC): la lectura de «{nombre}» quedó incompleta.");
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls/Formato (CxC): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    println!(
        "  CxC › {} dimensiones leídas de {} ({} peticiones, desde {desde_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );

    let veredicto_nulos = cxc::nulos::nulos(&campos, &dms_de);
    println!(
        "  Nulls o *NA (CxC, {} dimensiones): {:.2} / 10 · {}",
        campos.len(),
        Nota(veredicto_nulos.calificacion),
        veredicto_nulos.motivo
    );
    for dms in &veredicto_nulos.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = cxc::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    let roles: BTreeMap<String, cxc::formateo_default::Rol> = por_leer
        .iter()
        .map(|(slug, nombre)| (nombre.clone(), cxc::formateo_default::rol_de(slug, nombre)))
        .collect();
    let veredicto_formato = cxc::formateo_default::formateo(&campos, &roles, &dms_de);
    println!("  Formato de datos (CxC): {:.2} / 10 · {}", Nota(veredicto_formato.calificacion), veredicto_formato.motivo);
    for dms in &veredicto_formato.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_formato = salida::criterio_de_nulls(&veredicto_formato);
    criterio_formato.criterio = "Formato de datos".to_string();
    criterio_formato.regla = cxc::formateo_default::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_formato, "formateo de datos");
    }
    criterios.push(criterio_formato);

    // Prefijos en dimensiones claves: la dimensión Clientes, con la regla de Venta Autos.
    if !evaluar_prefijos_activo() {
        // Prefijos apagados.
    } else if !tiene(cxc::prefijos_claves::DIMENSION) {
        println!("  Prefijos (CxC): el cubo no trae la dimensión clientes.");
    } else {
        let formato = venta_autos::prefijos_claves::formato_de_cliente(&cliente.identificador);
        match cxc::prefijos_claves::leer(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            &dimension,
            desde_mes,
            hasta_mes,
            &cliente.identificador,
            formato,
        )
        .await
        {
            Ok(datos) => {
                let veredicto = cxc::prefijos_claves::prefijos_de_cxc(&datos, formato, &dms_de);
                println!(
                    "  Prefijos en claves (CxC): {} · {}",
                    nota_o_sin_nota(veredicto.calificacion),
                    veredicto.motivo
                );
                if !datos.sin_ubicar.is_empty() {
                    println!(
                        "  Aviso: {} nombres de clientes no se encontraron en el catálogo (ej.: {}).",
                        datos.sin_ubicar.len(),
                        datos.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
                    );
                }
                let mut criterio = salida::criterio_de_prefijos_de_cxc(&veredicto);
                if !datos.completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "prefijos");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Prefijos (CxC): {error}"),
        }
    }

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    // El nombre del cubo es el que usa el frontend para contar los cubos que se califican («CxC»).
    let cubo = salida::cubo("CxC", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_CXC, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Evalúa el cubo «Venta vs inventario» («Ventas vs Días Inv Mayor» en Artus) de un cliente. Por ahora solo lleva Información
/// actualizada con FechaFinOP, igual que Objetivos Autos (ver `venta_vs_inventario`). Guarda el JSON en
/// `evaluaciones\venta vs inventario\<CLIENTE>.json` y, si hay backend, lo envía.
async fn evaluar_venta_vs_inventario(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_VENTA_VS_INVENTARIO) {
        println!("  No tiene el cubo \"Venta vs inventario\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Venta vs inventario:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_VENTA_VS_INVENTARIO).await?
    else {
        return Err("el catálogo trae \"Venta vs inventario\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Venta vs inventario no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    let indicador = artus::INDICADOR_DE_VENTA_VS_INVENTARIO;
    if !esquema.indicadores.iter().any(|i| i == indicador) {
        return Err(format!("al cubo de Venta vs inventario le falta el indicador \"{indicador}\""));
    }
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    // Lo que el cliente no trae (p. ej. Sucursal) se ignora: no se lee ni se califica, y el examen vale los 10 puntos.
    let presentes = objetivo_servicios::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    if !presentes.faltantes().is_empty() {
        println!("  Homologación (Venta vs inventario): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.", presentes.faltantes().join(", "));
    }

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let (desde_mes, hasta_mes) = calendario::periodo_evaluado(hoy);

    // Una sola lectura del mes: de ella salen FechaFinOP, homologación, Nulls y Formato (el almacén vive hasta el final).
    let por_leer = venta_vs_inventario::formateo_default::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let _almacen = activar_lectura_unica_del_mes(
        http,
        cliente,
        &token,
        &esquema,
        &dimension,
        indicador,
        &por_leer,
        &objetivo_servicios::homologacion::DIMENSIONES,
        desde_mes,
        hasta_mes,
        "Venta vs inventario",
    )
    .await;
    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();
    if let Some(criterio) = criterio_de_fin_op(
        http,
        cliente,
        &token,
        "Venta vs inventario",
        esquema.clave,
        esquema.dimensiones.iter().any(|d| d == artus::DIMENSION_DE_FIN_DE_OP),
        indicador,
        &dimension,
        &dms_de,
        hoy,
    )
    .await
    {
        criterios.push(criterio);
    }

    // Homologación: Compañía y Sucursal llenas con sus subatributos (mismo examen que Objetivos Servicio).
    match venta_vs_inventario::homologacion::filas(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        &dimension,
        presentes,
        desde_mes,
        hasta_mes,
    )
    .await
    {
        Ok((filas, completa)) => {
            let veredicto = venta_vs_inventario::homologacion::homologacion_de("Venta vs inventario", &filas, &dms_de, presentes);
            println!(
                "  Homologación (Venta vs inventario, {} filas): {}",
                filas.len(),
                nota_o_sin_nota(veredicto.calificacion)
            );
            println!("  {}", veredicto.motivo);
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            criterio.regla = venta_vs_inventario::homologacion::REGLA_TEXTO.to_string();
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Err(error) => println!("  Homologación (Venta vs inventario): {error}"),
    }

    // Nulls o *NA y Formato de datos: leen las mismas dimensiones (todas las del cubo menos el servidor y las de tiempo),
    // una sola vez, y las dos calificaciones se arman sobre esa lectura (ver venta_vs_inventario::nulos y ::formateo_default).
    let peticiones_antes = red::peticiones();
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            indicador,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls/Formato (Venta vs inventario): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    println!(
        "  Venta vs inventario › {} dimensiones leídas de {} ({} peticiones, desde {desde_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );

    let veredicto_nulos = venta_vs_inventario::nulos::nulos(&campos, &dms_de);
    println!("  Nulls o *NA (Venta vs inventario): {:.2} / 10 · {}", Nota(veredicto_nulos.calificacion), veredicto_nulos.motivo);
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = venta_vs_inventario::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    let roles: BTreeMap<String, venta_vs_inventario::formateo_default::Rol> = por_leer
        .iter()
        .map(|(slug, nombre)| (nombre.clone(), venta_vs_inventario::formateo_default::rol_de(slug, nombre)))
        .collect();
    let veredicto_formato = venta_vs_inventario::formateo_default::formateo(&campos, &roles, &dms_de);
    println!(
        "  Formato de datos (Venta vs inventario): {:.2} / 10 · {}",
        Nota(veredicto_formato.calificacion), veredicto_formato.motivo
    );
    let mut criterio_formato = salida::criterio_de_nulls(&veredicto_formato);
    criterio_formato.criterio = "Formato de datos".to_string();
    criterio_formato.regla = venta_vs_inventario::formateo_default::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_formato, "formateo de datos");
    }
    criterios.push(criterio_formato);

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes en curso: {agregados} servidor(es) quedan sin nota (no cuentan en los promedios).");
    }

    lectura::desactivar_base();
    let cubo = salida::cubo("Venta vs Inventario", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_VENTA_VS_INVENTARIO, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Imprime en pantalla el resultado de un criterio de Finanzas: el cubo, cada DMS y cada servidor con su nota.
fn mostrar_resultado_de_finanzas(titulo: &str, resultado: &finanzas::Resultado) {
    println!("  {titulo}: {} · {}", nota_o_sin_nota(resultado.calificacion), resultado.motivo);
    for dms in &resultado.dms {
        println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.0} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
}

/// Evalúa el cubo «Finanzas» de un cliente: homologación (Compañía y Sucursal), información negativa o positiva, nulls o
/// *NA, formato de datos y las tres consideraciones del cubo (Cuentas por mapear, Balanceo de finanzas y Saldo mensual
/// final), con Información actualizada sobre FechaFinOP. Todo lo demás se revisa en el mes más reciente que tenga datos (ver
/// `finanzas`). No lleva Prefijos. Guarda el JSON en `evaluaciones\finanzas\<CLIENTE>.json` y, si hay backend, lo envía.
async fn evaluar_finanzas(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    cliente: &Credenciales,
    hoy: NaiveDate,
    fecha_esperada: NaiveDate,
) -> Result<(), String> {
    let inicio = std::time::Instant::now();
    artus::fijar_compania_del_cliente(&cliente.identificador);
    let token = cliente.iniciar_sesion(http).await?;
    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    if !cubos.iter().any(|cubo| cubo.slug == artus::SLUG_DEL_CUBO_DE_FINANZAS) {
        println!("  No tiene el cubo \"Finanzas\"; no hay nada que evaluar ahí.");
        return Ok(());
    }
    println!("  Finanzas:");
    let Some(esquema) =
        artus::esquema_del_cubo(http, &cliente.direccion_api, &token, artus::SLUG_DEL_CUBO_DE_FINANZAS).await?
    else {
        return Err("el catálogo trae \"Finanzas\" pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo de Finanzas no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);
    // Reporte, Rubro y Mes sí son indispensables (los saldos se leen con ellos); Compañía y Sucursal solo se ignoran.
    let faltan = artus::dimensiones_que_faltan(&["reporte", "rubro", "mes"], &esquema.dimensiones);
    if !faltan.is_empty() {
        return Err(format!("al cubo de Finanzas le faltan: {}", faltan.join(", ")));
    }
    // Lo que el cliente no trae (p. ej. Sucursal) se ignora: no se lee ni se califica, y el examen vale los 10 puntos.
    let presentes = objetivo_servicios::homologacion::Presentes::del_cubo(&esquema.dimensiones);
    if !presentes.faltantes().is_empty() {
        println!("  Homologación (Finanzas): el cubo no trae {}; se ignora y el examen se hace con lo que sí trae.", presentes.faltantes().join(", "));
    }
    for indicador in [artus::INDICADOR_DE_FINANZAS, artus::INDICADOR_DE_SALDO_MENSUAL, artus::INDICADOR_DE_SALDO_INICIAL] {
        if !esquema.indicadores.iter().any(|i| i == indicador) {
            return Err(format!("al cubo de Finanzas le falta el indicador \"{indicador}\""));
        }
    }
    let tiene = |nombre: &str| esquema.dimensiones.iter().any(|d| d == nombre);
    artus::fijar_dimensiones_del_cubo(&esquema.nombres_de_dimensiones);

    let peticiones_al_inicio = red::peticiones();
    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;
    let mut criterios: Vec<CriterioDelArchivo> = Vec::new();

    // Información actualizada: la FechaFinOP de cada servidor debe ser la del día actual (ver `informacion_fin_op`).
    if let Some(criterio) = criterio_de_fin_op(
        http,
        cliente,
        &token,
        "Finanzas",
        esquema.clave,
        tiene(artus::DIMENSION_DE_FIN_DE_OP),
        artus::INDICADOR_DE_FINANZAS,
        &dimension,
        &dms_de,
        hoy,
    )
    .await
    {
        criterios.push(criterio);
    }

    // Los tres saldos por compañía, reporte, rubro y mes: de aquí salen el mes que se evalúa, la información negativa o
    // positiva, el balanceo y el saldo mensual.
    let (saldos, saldos_completos) = finanzas::leer_saldos(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        &dimension,
        finanzas::inicio_de_la_lectura(hoy),
        calendario::fin_del_periodo(hoy),
    )
    .await?;
    avisar_si_incompleta("saldos", saldos_completos);
    let Some(mes) = finanzas::mes_mas_reciente(&saldos) else {
        println!("  El cubo de Finanzas no tiene saldos en el periodo; los criterios quedan sin nota.");
        let mut sin_datos: Vec<CriterioDelArchivo> = std::mem::take(&mut criterios);
        for (criterio, regla) in [
            ("Homologación", finanzas::homologacion::REGLA_TEXTO),
            ("Información negativa o positiva", finanzas::signos::REGLA_TEXTO),
            ("Nulls, NA o vacíos", finanzas::nulos::REGLA_TEXTO),
            ("Formato de datos", finanzas::formateo_default::REGLA_TEXTO),
            ("Cuentas por mapear", finanzas::consideraciones::REGLA_DE_CUENTAS),
            ("Balanceo de finanzas", finanzas::consideraciones::REGLA_DE_BALANCEO),
            ("Saldo mensual final", finanzas::consideraciones::REGLA_DE_SALDO_MENSUAL),
        ] {
            sin_datos.push(salida::criterio_no_aplica(criterio, regla, "el cubo no tiene saldos en el periodo"));
        }
        let cubo = salida::cubo("Finanzas", hoy, fecha_esperada, sin_datos);
        let archivo = salida::ArchivoDelCliente {
            cliente: cliente.identificador.clone(),
            tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
            cubo,
        };
        let ruta = salida::guardar_en(&salida::CARPETA_DE_FINANZAS, &cliente.identificador, &archivo)?;
        println!("  Archivo guardado: {} ({} peticiones)", ruta.display(), red::peticiones() - peticiones_al_inicio);
        enviar_al_backend(http, backend, &archivo).await;
        return Ok(());
    };
    let (desde_mes, hasta_mes) =
        finanzas::ventana_del_mes(&mes, calendario::fin_del_periodo(hoy)).ok_or_else(|| format!("el mes «{mes}» del cubo de Finanzas no es AAAA/MM"))?;
    println!("  Finanzas › mes evaluado: {mes} ({} filas de saldos).", saldos.len());

    // Homologación: Compañía y Sucursal llenas con sus subatributos.
    match finanzas::homologacion::filas(http, &cliente.direccion_api, &token, esquema.clave, &dimension, presentes, desde_mes, hasta_mes).await {
        Ok((filas, completa)) => {
            let veredicto = finanzas::homologacion::homologacion_de("Finanzas", &filas, &dms_de, presentes);
            println!("  Homologación (Finanzas, {} filas): {}", filas.len(), nota_o_sin_nota(veredicto.calificacion));
            println!("  {}", veredicto.motivo);
            for dms in &veredicto.dms {
                println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.examen.as_ref().map(|e| e.calificacion)));
                if let Some(examen) = &dms.examen {
                    println!("      {}", examen.motivo);
                }
            }
            let mut criterio = salida::criterio_de_homologacion_de_objetivo(&veredicto);
            criterio.regla = finanzas::homologacion::REGLA_TEXTO.to_string();
            if !completa {
                salida::marcar_lectura_incompleta(&mut criterio, "homologación");
            }
            criterios.push(criterio);
        }
        Err(error) => println!("  Homologación (Finanzas): {error}"),
    }

    // Información negativa o positiva: los saldos concuerdan con su signo.
    let signos = finanzas::signos::informacion_negativa_positiva(&saldos, &dms_de);
    mostrar_resultado_de_finanzas("Información negativa o positiva (Finanzas)", &signos);
    let mut criterio_signos =
        salida::criterio_de_finanzas("Información negativa o positiva", finanzas::signos::REGLA_TEXTO, &signos);
    if !saldos_completos {
        salida::marcar_lectura_incompleta(&mut criterio_signos, "saldos");
    }
    criterios.push(criterio_signos);

    // Nulls o *NA y Formato de datos: leen las mismas dimensiones (todas las del cubo menos el servidor y las de tiempo) del
    // mes evaluado, una sola vez; Nulls revisa las que le tocan (ver finanzas::nulos) y Formato de datos todas.
    let por_leer = finanzas::formateo_default::dimensiones_a_revisar(&esquema.nombres_de_dimensiones, &dimension);
    let peticiones_antes = red::peticiones();
    let mut dimensiones_completas = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            artus::INDICADOR_DE_FINANZAS,
            &dimension,
            slug,
            nombre,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    dimensiones_completas = false;
                    println!("  Nulls/Formato (Finanzas): la lectura de «{nombre}» quedó incompleta.");
                }
                campos.push(campo);
            }
            Err(error) => {
                dimensiones_completas = false;
                println!("  Nulls/Formato (Finanzas): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    println!(
        "  Finanzas › {} dimensiones leídas de {} ({} peticiones, {desde_mes} a {hasta_mes}).",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes
    );

    let veredicto_nulos = finanzas::nulos::nulos(&campos, &dms_de);
    println!(
        "  Nulls o *NA (Finanzas, {} dimensiones): {:.2} / 10 · {}",
        campos.len(),
        Nota(veredicto_nulos.calificacion),
        veredicto_nulos.motivo
    );
    for dms in &veredicto_nulos.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_nulos = salida::criterio_de_nulls(&veredicto_nulos);
    criterio_nulos.regla = finanzas::nulos::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_nulos, "nulls");
    }
    criterios.push(criterio_nulos);

    let roles: BTreeMap<String, finanzas::formateo_default::Rol> = por_leer
        .iter()
        .map(|(slug, nombre)| (nombre.clone(), finanzas::formateo_default::rol_de(slug, nombre)))
        .collect();
    let veredicto_formato = finanzas::formateo_default::formateo(&campos, &roles, &dms_de);
    println!("  Formato de datos (Finanzas): {:.2} / 10 · {}", Nota(veredicto_formato.calificacion), veredicto_formato.motivo);
    for dms in &veredicto_formato.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    let mut criterio_formato = salida::criterio_de_nulls(&veredicto_formato);
    criterio_formato.criterio = "Formato de datos".to_string();
    criterio_formato.regla = finanzas::formateo_default::REGLA_TEXTO.to_string();
    if !dimensiones_completas {
        salida::marcar_lectura_incompleta(&mut criterio_formato, "formateo de datos");
    }
    criterios.push(criterio_formato);

    // Consideraciones del modelo: Cuentas por mapear, Balanceo de finanzas y Saldo mensual final.
    if !tiene("cuenta-contable") {
        println!("  Cuentas por mapear (Finanzas): el cubo no trae la dimensión cuenta-contable; no se califica.");
    } else {
        match finanzas::consideraciones::leer_cuentas(
            http,
            &cliente.direccion_api,
            &token,
            esquema.clave,
            &dimension,
            desde_mes,
            hasta_mes,
        )
        .await
        {
            Ok((cuentas, completa)) => {
                let resultado = finanzas::consideraciones::cuentas_por_mapear(&cuentas, &dms_de);
                mostrar_resultado_de_finanzas("Cuentas por mapear (Finanzas)", &resultado);
                let mut criterio = salida::criterio_de_finanzas(
                    "Cuentas por mapear",
                    finanzas::consideraciones::REGLA_DE_CUENTAS,
                    &resultado,
                );
                if !completa {
                    salida::marcar_lectura_incompleta(&mut criterio, "cuentas contables");
                }
                criterios.push(criterio);
            }
            Err(error) => println!("  Cuentas por mapear (Finanzas): no se pudo leer: {error}"),
        }
    }

    let balanceo = finanzas::consideraciones::balanceo(&saldos, &dms_de);
    mostrar_resultado_de_finanzas("Balanceo de finanzas (Finanzas)", &balanceo);
    let mut criterio_balanceo =
        salida::criterio_de_finanzas("Balanceo de finanzas", finanzas::consideraciones::REGLA_DE_BALANCEO, &balanceo);
    if !saldos_completos {
        salida::marcar_lectura_incompleta(&mut criterio_balanceo, "saldos");
    }
    criterios.push(criterio_balanceo);

    let saldo_mensual = finanzas::consideraciones::saldo_mensual_final(&saldos, &dms_de);
    mostrar_resultado_de_finanzas("Saldo mensual final (Finanzas)", &saldo_mensual);
    let mut criterio_saldo_mensual = salida::criterio_de_finanzas(
        "Saldo mensual final",
        finanzas::consideraciones::REGLA_DE_SALDO_MENSUAL,
        &saldo_mensual,
    );
    if !saldos_completos {
        salida::marcar_lectura_incompleta(&mut criterio_saldo_mensual, "saldos");
    }
    criterios.push(criterio_saldo_mensual);

    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

    // El nombre del cubo es el que usa el frontend para contar los cubos que se califican («Finanzas»).
    let cubo = salida::cubo("Finanzas", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        tiempo_de_evaluacion: salida::formato_de_tiempo(inicio.elapsed()),
        cubo,
    };
    let ruta_del_archivo = salida::guardar_en(&salida::CARPETA_DE_FINANZAS, &cliente.identificador, &archivo)?;
    println!(
        "  Archivo guardado: {} ({} peticiones)",
        ruta_del_archivo.display(),
        red::peticiones() - peticiones_al_inicio
    );
    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Las filas (servidor, fecha, existencia) de cada campo de fecha de Inventario Refacciones, desde el inicio del periodo hasta hoy, con
/// existencia distinta de 0. Devuelve también si todas las lecturas quedaron completas.
async fn leer_fechas_de_refacciones(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave: i64,
    dimension: &str,
    hoy: NaiveDate,
) -> Result<(Vec<(&'static str, Vec<inventario_autos::informacion_actualizada::FilaDeInventario>)>, bool), String> {
    let mut por_campo = Vec::new();
    let mut completa = true;
    for (slug, nombre) in inventario_refacciones::informacion_actualizada::CAMPOS {
        let leido = lectura::leer_filtrada_con_indicador(
            http,
            direccion_api,
            token,
            clave,
            artus::INDICADOR_DE_EXISTENCIA_DE_REFACCIONES,
            &[dimension, slug],
            &[],
            calendario::inicio_de_la_revision(hoy),
            hoy + Days::new(1),
        )
        .await?;
        completa &= leido.completa;
        let filas: Vec<inventario_autos::informacion_actualizada::FilaDeInventario> = leido
            .filas
            .iter()
            .filter_map(|fila| {
                Some(inventario_autos::informacion_actualizada::FilaDeInventario {
                    servidor: fila.valores.first()?.clone()?,
                    sucursal: None,
                    fecha: fila.valores.get(1)?.clone()?,
                    unidades: fila.unidades,
                })
            })
            .collect();
        por_campo.push((nombre, filas));
    }
    Ok((por_campo, completa))
}

/// Homologación del cubo «Inventario Refacciones»: Compañía y Sucursal llenas, con sus subatributos (ver
/// `inventario_refacciones::homologacion`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_homologacion_de_refacciones(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dimensiones_del_cubo: &[String],
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    use inventario_refacciones::homologacion::{DIMENSIONES, REGLA_TEXTO};

    let mut pedidas: Vec<&str> = vec![dimension_de_servidor];
    pedidas.extend(DIMENSIONES.iter().map(|(slug, _, _)| *slug));
    let faltan = artus::dimensiones_que_faltan(&pedidas, dimensiones_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) =
        inventario_refacciones::homologacion::filas(http, direccion_api, token, clave_del_cubo, &pedidas, desde, hasta)
            .await?;
    let veredicto = inventario_refacciones::homologacion::homologacion(&filas, dms_de);

    println!(
        "  Inventario Refacciones › Homologación ({} dimensiones, {} filas con existencia, desde {}):",
        DIMENSIONES.len(),
        veredicto.filas_evaluadas,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de homologación: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_homologacion(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "homologación");
    }
    Ok(criterio)
}

/// Nulos, NA o vacíos del cubo «Inventario Refacciones»: compañía, sucursal, refacción, número de refacción y marca de
/// sucursal sin NULL, *NA ni vacíos (ver `inventario_refacciones::nulos`). Cada dimensión se lee por separado.
#[allow(clippy::too_many_arguments)]
async fn criterio_de_nulos_de_refacciones(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    nombres: &[(String, String)],
    dms_de: &BTreeMap<String, String>,
    leido_por_formato: &[inventario_autos::nulos::CampoAdicional],
    formato_completo: bool,
) -> Result<CriterioDelArchivo, String> {
    use inventario_refacciones::nulos::{DIMENSIONES, REGLA_TEXTO};

    let slugs_del_cubo: Vec<String> = nombres.iter().map(|(slug, _)| slug.clone()).collect();
    let mut por_leer: Vec<(String, String)> =
        DIMENSIONES.iter().map(|(slug, nombre)| (slug.to_string(), nombre.to_string())).collect();
    let numero = inventario_refacciones::numero_de_refaccion(nombres);
    match &numero {
        Some((slug, nombre)) => {
            println!("  Inventario Refacciones › número de refacción: «{nombre}» ({slug}).");
            por_leer.push((slug.clone(), "Número de refacción".to_string()));
        }
        None => return Err("el cubo no trae el número de refacción (ni «Codigo Parte»)".to_string()),
    }
    let pedidas: Vec<&str> = por_leer.iter().map(|(slug, _)| slug.as_str()).collect();
    let faltan = artus::dimensiones_que_faltan(&pedidas, &slugs_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let peticiones_antes = red::peticiones();
    let mut completa = true;
    let mut campos: Vec<inventario_autos::nulos::CampoAdicional> = Vec::new();
    for (slug, nombre) in &por_leer {
        match inventario_autos::nulos::leer_campo_con_indicador(
            http,
            direccion_api,
            token,
            clave_del_cubo,
            artus::INDICADOR_DE_EXISTENCIA_DE_REFACCIONES,
            dimension_de_servidor,
            slug,
            nombre,
            desde,
            hasta,
        )
        .await
        {
            Ok((campo, completo)) => {
                if !completo {
                    completa = false;
                }
                campos.push(campo);
            }
            Err(error) => {
                completa = false;
                println!("  Nulos (Inventario Refacciones): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    let mut veredicto = inventario_refacciones::nulos::nulos(&campos, dms_de);
    // Las fechas (y las filas sin existencia) las lee Formato de datos: lo que detecta también baja este criterio.
    inventario_autos::nulos::sumar_campos(&mut veredicto, leido_por_formato, dms_de, inventario_autos::nulos::TEXTOS_DE_NULOS);
    completa &= formato_completo;

    println!(
        "  Inventario Refacciones › Nulos, NA o vacíos ({} dimensiones leídas de {}, {} peticiones, desde {}):",
        campos.len(),
        por_leer.len(),
        red::peticiones() - peticiones_antes,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de nulos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_nulls(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "nulos");
    }
    Ok(criterio)
}

/// Formato de datos del cubo «Inventario Refacciones»: la regla de los campos de fecha de Venta Autos, más Fecha Alta
/// Refacción y Número Refacción llenos obligatoriamente (ver `inventario_refacciones::formato_datos`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_formato_de_refacciones(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    nombres: &[(String, String)],
    dms_de: &BTreeMap<String, String>,
) -> Result<(CriterioDelArchivo, Vec<inventario_autos::nulos::CampoAdicional>, bool), String> {
    use inventario_refacciones::formato_datos::{Campo, REGLA_TEXTO, datos, es_campo_de_fecha};

    let numero = inventario_refacciones::numero_de_refaccion(nombres);
    let numero_slug = numero.as_ref().map(|(slug, _)| slug.as_str());
    // Los campos de fecha y, si no es de fecha, el número de refacción.
    let campos: Vec<Campo> = nombres
        .iter()
        .filter(|(slug, _)| slug.as_str() != dimension_de_servidor)
        .map(|(slug, nombre)| Campo { slug: slug.clone(), nombre: nombre.clone() })
        .filter(|campo| es_campo_de_fecha(campo) || numero_slug == Some(campo.slug.as_str()))
        .collect();
    if numero.is_none() {
        println!("  Formato de datos (Inventario Refacciones): el cubo no trae el número de refacción; solo se exige la fecha de alta.");
    }
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (observaciones, incompletos, peticiones) = datos::observaciones(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        &campos,
        desde,
        hasta,
    )
    .await?;

    let veredicto = inventario_refacciones::formato_datos::formato_de_datos(&observaciones, dms_de, numero_slug);
    println!(
        "  Inventario Refacciones › Formato de datos ({} campos, {} observaciones, {} peticiones, desde {}):",
        campos.len(),
        observaciones.len(),
        peticiones,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    if !incompletos.is_empty() {
        println!("  Campos incompletos (tope de 5000 filas): {}", incompletos.join(", "));
    }
    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_formato(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !incompletos.is_empty() {
        salida::marcar_lectura_incompleta(&mut criterio, "formato de datos");
    }
    let mut leido = Vec::new();
    for observacion in &observaciones {
        let nombre = if numero_slug == Some(observacion.campo.slug.as_str()) { "Número de refacción" } else { &observacion.campo.nombre };
        inventario_autos::nulos::anotar(&mut leido, nombre, Some(&observacion.servidor), observacion.valor.as_deref(), 0.0);
    }
    Ok((criterio, leido, incompletos.is_empty()))
}

/// Formato de datos del cubo «Inventario Autos»: la misma regla que en Venta Autos sobre los campos de fecha del cubo,
/// leídos con el indicador de existencia (ver `inventario_autos::formato_datos`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_formato_de_inventario(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
    nombres: &[(String, String)],
) -> Result<(CriterioDelArchivo, Vec<inventario_autos::nulos::CampoAdicional>), String> {
    use inventario_autos::formato_datos::{Campo, datos};

    // Solo los campos de fecha: el criterio no revisa los demás.
    let campos: Vec<Campo> = nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor)
        .map(|(slug, nombre)| Campo { slug: slug.clone(), nombre: nombre.clone() })
        .filter(|campo| inventario_autos::formato_datos::es_campo_de_fecha(campo))
        .collect();
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (observaciones, incompletos, peticiones) = datos::observaciones(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        &campos,
        desde,
        hasta,
    )
    .await?;

    let veredicto = inventario_autos::formato_datos::formato_de_datos(&observaciones, dms_de);
    println!(
        "  Inventario Autos › Formato de datos ({} campos, {} observaciones, {} peticiones, desde {}):",
        campos.len(),
        observaciones.len(),
        peticiones,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    if !incompletos.is_empty() {
        println!("  Campos incompletos (tope de 5000 filas): {}", incompletos.join(", "));
    }
    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_formato(&veredicto);
    if !incompletos.is_empty() {
        salida::marcar_lectura_incompleta(&mut criterio, "formato de datos");
    }
    let mut leido = Vec::new();
    for observacion in &observaciones {
        inventario_autos::nulos::anotar(&mut leido, &observacion.campo.nombre, Some(&observacion.servidor), observacion.valor.as_deref(), 0.0);
    }
    Ok((criterio, leido))
}

/// Homologación del cubo «Inventario Autos»: compañía, sucursal y marca de sucursal llenas; tipo de vehículo y versión sin
/// NA (ver `inventario_autos::homologacion`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_homologacion_de_inventario(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dimensiones_del_cubo: &[String],
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    use inventario_autos::homologacion::{DIMENSIONES, REGLA_TEXTO};

    let mut pedidas: Vec<&str> = vec![dimension_de_servidor];
    pedidas.extend(DIMENSIONES.iter().map(|(slug, _, _)| *slug));
    let faltan = artus::dimensiones_que_faltan(&pedidas, dimensiones_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = inventario_autos::homologacion::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &pedidas,
        desde,
        hasta,
    )
    .await?;
    let veredicto = inventario_autos::homologacion::homologacion(&filas, dms_de);

    println!(
        "  Inventario Autos › Homologación ({} dimensiones, {} filas con existencia, desde {}):",
        DIMENSIONES.len(),
        veredicto.filas_evaluadas,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de homologación: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_homologacion(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "homologación");
    }
    Ok(criterio)
}

/// Información duplicada del cubo «Inventario Autos»: un VIN no puede sumar más de 1 unidad de existencia (ver
/// `inventario_autos::informacion_duplicada`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_duplicados_de_inventario(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dimensiones_del_cubo: &[String],
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    use inventario_autos::informacion_duplicada::{DIMENSIONES, REGLA_TEXTO};

    let mut pedidas: Vec<&str> = vec![dimension_de_servidor];
    pedidas.extend(DIMENSIONES);
    let faltan = artus::dimensiones_que_faltan(&pedidas, dimensiones_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = inventario_autos::informacion_duplicada::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;
    let veredicto = inventario_autos::informacion_duplicada::duplicados(&filas, dms_de);

    println!(
        "  Inventario Autos › Información duplicada ({} filas con existencia, desde {}):",
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de información duplicada: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_duplicados(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "información duplicada");
    }
    Ok(criterio)
}

/// Nulos, NA o vacíos del cubo «Inventario Autos»: todas las dimensiones que usan los criterios de Inventario sin NULL,
/// *NA ni vacíos. Las propias (compañía, sucursal, tipo de vehículo, versión, nuevo/usado y marca de sucursal) se leen
/// juntas; el VIN, los campos de fecha de Formato de datos y la fecha de Información actualizada de la ruta de cada
/// servidor se leen de uno en uno (ver `inventario_autos::nulos`). `nombres` son (slug, nombre) de las dimensiones del
/// cubo y `ruta_de_servidor` dice qué fecha usa Información actualizada en cada servidor.
#[allow(clippy::too_many_arguments)]
async fn criterio_de_nulos_de_inventario(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dimensiones_del_cubo: &[String],
    nombres: &[(String, String)],
    dms_de: &BTreeMap<String, String>,
    ruta_de_servidor: &dyn Fn(&str) -> inventario_autos::informacion_actualizada::Ruta,
    leido_por_formato: &[inventario_autos::nulos::CampoAdicional],
) -> Result<CriterioDelArchivo, String> {
    use inventario_autos::informacion_actualizada::Ruta;
    use inventario_autos::nulos::{CampoAdicional, DIMENSIONES, REGLA_TEXTO};

    let mut pedidas: Vec<&str> = vec![dimension_de_servidor];
    pedidas.extend(DIMENSIONES.iter().map(|(slug, _)| *slug));
    let faltan = artus::dimensiones_que_faltan(&pedidas, dimensiones_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = inventario_autos::homologacion::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        &pedidas,
        desde,
        hasta,
    )
    .await?;
    // Los demás campos que usan los criterios de Inventario: cada campo de fecha de Formato de datos (para todos los
    // servidores, como ese criterio), la fecha de Información actualizada solo en los servidores que la usan (FinOP o
    // Entrada de inventario, si Formato de datos no la revisa ya) y el VIN de Información duplicada.
    let tiene = |slug: &str| dimensiones_del_cubo.iter().any(|dimension| dimension.as_str() == slug);
    let nombre_de = |slug: &str| -> String {
        nombres
            .iter()
            .find(|(candidato, _)| candidato.as_str() == slug)
            .map(|(_, nombre)| nombre.clone())
            .unwrap_or_else(|| slug.to_string())
    };
    let propias: Vec<&str> = DIMENSIONES.iter().map(|(slug, _)| *slug).collect();
    // (slug, nombre, ruta): con ruta, el campo solo cuenta en los servidores que usan esa ruta.
    let mut por_leer: Vec<(String, String, Option<Ruta>)> = Vec::new();
    for (slug, nombre) in nombres {
        if slug.as_str() == dimension_de_servidor || propias.contains(&slug.as_str()) {
            continue;
        }
        let campo = inventario_autos::formato_datos::Campo { slug: slug.clone(), nombre: nombre.clone() };
        if inventario_autos::formato_datos::es_campo_de_fecha(&campo) {
            por_leer.push((slug.clone(), nombre.clone(), None));
        }
    }
    // Campos que siempre se revisan, para todos los servidores, aunque su nombre no diga «FECHA». Se buscan en el cubo por
    // su slug o por su nombre sin acentos ni signos («Número Inventario», «numero-inventario»).
    for buscado in ["FECHADEMO", "FECHAENTRADAINVENTARIO", "VIN", "NUMEROINVENTARIO"] {
        let encontrado = nombres.iter().find(|(slug, nombre)| {
            backend::normalizar(slug) == buscado || backend::normalizar(nombre) == buscado
        });
        match encontrado {
            Some((slug, nombre)) => {
                if slug.as_str() != dimension_de_servidor
                    && !por_leer.iter().any(|(existente, _, _)| existente == slug)
                {
                    por_leer.push((slug.clone(), nombre.clone(), None));
                }
            }
            None => println!("  Nulos (Inventario Autos): el cubo no trae el campo «{buscado}»; no se revisa."),
        }
    }
    for (slug, ruta) in [
        (artus::DIMENSION_DE_FIN_DE_OP, Ruta::FechaFinOp),
        (artus::DIMENSION_DE_ENTRADA_DE_INVENTARIO, Ruta::FechaEntradaInv),
    ] {
        if tiene(slug) && !por_leer.iter().any(|(existente, _, _)| existente.as_str() == slug) {
            por_leer.push((slug.to_string(), nombre_de(slug), Some(ruta)));
        }
    }

    let mut completa = completa;
    let peticiones_de_campos = red::peticiones();
    let mut campos: Vec<CampoAdicional> = Vec::new();
    for (slug, nombre, ruta) in &por_leer {
        match inventario_autos::nulos::leer_campo(
            http,
            direccion_api,
            token,
            clave_del_cubo,
            dimension_de_servidor,
            slug,
            nombre,
            desde,
            hasta,
        )
        .await
        {
            Ok((mut campo, completo)) => {
                if !completo {
                    completa = false;
                }
                if let Some(ruta) = ruta {
                    campo.filas.retain(|fila| ruta_de_servidor(fila.servidor.as_deref().unwrap_or("")) == *ruta);
                }
                campos.push(campo);
            }
            // Un campo que no se pudo leer no tumba el criterio: se avisa y la lectura queda como incompleta.
            Err(error) => {
                completa = false;
                println!("  Nulos (Inventario Autos): no se pudo leer «{nombre}»: {error}");
            }
        }
    }
    let mut veredicto = inventario_autos::nulos::nulos(&filas, &campos, dms_de);
    // Formato de datos lee también las filas sin existencia: lo que detecta ahí baja igualmente este criterio.
    inventario_autos::nulos::sumar_campos(&mut veredicto, leido_por_formato, dms_de, inventario_autos::nulos::TEXTOS_DE_NULOS);

    println!(
        "  Inventario Autos › Nulos, NA o vacíos ({} dimensiones propias y {} campos de otros criterios [{} peticiones], {} filas con existencia, desde {}):",
        DIMENSIONES.len(),
        campos.len(),
        red::peticiones() - peticiones_de_campos,
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de nulos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_nulls(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "nulos");
    }
    Ok(criterio)
}

/// Información negativa o positiva del cubo «Venta Servicio y Refacciones»: por compañía, las cancelaciones no pasan del
/// 10 % del total de venta (ver `venta_servicio_refacciones::informacion_negativa_positiva`).
#[allow(clippy::too_many_arguments)]
async fn criterio_de_negativa_de_servicio(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dimensiones_del_cubo: &[String],
    dms_de: &BTreeMap<String, String>,
) -> Result<(CriterioDelArchivo, Vec<inventario_autos::nulos::CampoAdicional>, bool), String> {
    use venta_servicio_refacciones::informacion_negativa_positiva::{REGLA_TEXTO, datos, negativa_o_positiva};

    let pedidas = datos::dimensiones(dimension_de_servidor);
    let referencias: Vec<&str> = pedidas.iter().map(String::as_str).collect();
    let faltan = artus::dimensiones_que_faltan(&referencias, dimensiones_del_cubo);
    if !faltan.is_empty() {
        return Err(format!("el cubo no trae: {}", faltan.join(", ")));
    }

    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = datos::filas(http, direccion_api, token, clave_del_cubo, dimension_de_servidor, desde, hasta).await?;
    let veredicto = negativa_o_positiva(&filas, dms_de);

    println!(
        "  Venta Servicio y Refacciones › Información negativa o positiva ({} filas, desde {}):",
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de negativa o positiva: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_negativa_o_positiva(&veredicto);
    criterio.regla = REGLA_TEXTO.to_string();
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "negativa o positiva");
    }
    let mut leido = Vec::new();
    for fila in filas.iter().filter(|fila| fila.unidades.abs() > 1e-9) {
        inventario_autos::nulos::anotar(&mut leido, "Tipo de movimiento", fila.servidor.as_deref(), fila.tipo_de_movimiento.as_deref(), fila.unidades);
    }
    Ok((criterio, leido, completa))
}

/// Lee una vez el cubo de inventario para un campo de fecha: servidor, sucursal (si `con_sucursal`) y esa fecha, del mes en curso.
#[allow(clippy::too_many_arguments)]
async fn leer_filas_de_inventario(
    http: &Client,
    cliente: &Credenciales,
    token: &str,
    clave: i64,
    dimension: &str,
    dimension_de_fecha: &str,
    con_sucursal: bool,
    hoy: NaiveDate,
) -> Result<Vec<inventario_autos::informacion_actualizada::FilaDeInventario>, String> {
    let mut dimensiones: Vec<&str> = vec![dimension];
    if con_sucursal {
        dimensiones.push(artus::DIMENSION_DE_SUCURSAL);
    }
    dimensiones.push(dimension_de_fecha);
    let lectura = lectura::leer_filtrada_con_indicador(
        http,
        &cliente.direccion_api,
        token,
        clave,
        artus::INDICADOR_DE_EXISTENCIA,
        &dimensiones,
        &[],
        calendario::inicio_de_la_revision(hoy),
        hoy + Days::new(1),
    )
    .await?;
    avisar_si_incompleta("inventario", lectura.completa);
    Ok(lectura
        .filas
        .iter()
        .filter_map(|fila| {
            Some(inventario_autos::informacion_actualizada::FilaDeInventario {
                servidor: fila.valores.first()?.clone()?,
                sucursal: if con_sucursal { fila.valores.get(1).cloned().flatten() } else { None },
                fecha: fila.valores.last()?.clone()?,
                unidades: fila.unidades,
            })
        })
        .collect())
}

/// Reescribe con Claude Code las notas de todos los criterios de un cubo, igual que en Inventario Autos: cada nota solo
/// cambia si conserva sus datos. `REDACTAR_NOTAS=no` la apaga y `CLAUDE_EJECUTABLE` cambia la ruta del CLI.
async fn redactar_criterios_con_claude(criterios: &mut [salida::CriterioDelArchivo], cubo: &str) {
    if env::var("REDACTAR_NOTAS").is_ok_and(|valor| valor.trim().eq_ignore_ascii_case("no")) {
        println!("  Redacción de notas ({cubo}): apagada (REDACTAR_NOTAS=no).");
        return;
    }
    let ejecutable = env::var("CLAUDE_EJECUTABLE").unwrap_or_else(|_| redaccion::ejecutable_predeterminado());
    let (notas, posiciones) = redaccion::notas_del_cubo(criterios);
    if notas.is_empty() {
        return;
    }
    let total = notas.len();
    let mut paso_de_redaccion = traza::paso("Cierre · redacción de notas con Claude Code (proceso externo)");
    paso_de_redaccion.detalle(format!("{total} notas"));
    let resultado = tokio::task::spawn_blocking(move || redaccion::redactar_en_lotes(&notas, &ejecutable)).await;
    paso_de_redaccion.fin();
    match resultado {
        Ok((validas, error)) => {
            redaccion::aplicar_notas(criterios, &posiciones, &validas);
            println!(
                "  Redacción de notas ({cubo}, Claude Code, {}): {} de {total} notas reescritas.",
                redaccion::MODELO,
                validas.len()
            );
            if let Some(error) = error {
                println!("  Redacción de notas ({cubo}): {error}. Las demás se quedan con el texto fijo.");
            }
        }
        Err(_) => println!("  Redacción de notas ({cubo}): no se pudo ejecutar la redacción. Se quedan con el texto fijo."),
    }
}

/// Pide a Claude Code (Haiku 5.5, esfuerzo medio) que reescriba las notas de «Información actualizada». Cada nota se
/// cambia solo si conserva sus fechas, números y sucursales; si Claude Code falla, se queda el texto fijo.
/// `REDACTAR_NOTAS=no` lo apaga y `CLAUDE_EJECUTABLE` cambia la ruta del CLI.
async fn redactar_notas_con_claude(veredicto: &mut inventario_autos::informacion_actualizada::Veredicto) {
    if env::var("REDACTAR_NOTAS").is_ok_and(|valor| valor.trim().eq_ignore_ascii_case("no")) {
        println!("  Redacción de notas: apagada (REDACTAR_NOTAS=no).");
        return;
    }
    let ejecutable = env::var("CLAUDE_EJECUTABLE").unwrap_or_else(|_| redaccion::ejecutable_predeterminado());

    // Cada nota lleva un id que indica su posición en el veredicto (DMS, servidor).
    let mut posiciones: Vec<(usize, usize)> = Vec::new();
    let mut notas: Vec<redaccion::NotaPorRedactar> = Vec::new();
    for (d, dms) in veredicto.dms.iter().enumerate() {
        for (s, servidor) in dms.servidores.iter().enumerate() {
            if let (Some(texto), Some(calificacion)) = (&servidor.nota, servidor.calificacion) {
                notas.push(redaccion::NotaPorRedactar {
                    id: notas.len(),
                    texto: texto.clone(),
                    calificacion,
                    sucursales: servidor.sucursales.iter().map(|sucursal| sucursal.sucursal.clone()).collect(),
                });
                posiciones.push((d, s));
            }
        }
    }
    if notas.is_empty() {
        return;
    }

    let total = notas.len();
    let mut paso_de_redaccion = traza::paso("Cierre · redacción de notas con Claude Code (proceso externo)");
    paso_de_redaccion.detalle(format!("{total} notas"));
    let resultado = tokio::task::spawn_blocking(move || {
        let mut validas = BTreeMap::new();
        for lote in notas.chunks(redaccion::TAMANO_DE_LOTE) {
            match redaccion::llamar(&ejecutable, lote) {
                Ok(respuesta) => validas.extend(redaccion::notas_validas(lote, &respuesta)),
                Err(error) => return (validas, Some(error)),
            }
        }
        (validas, None)
    })
    .await;
    paso_de_redaccion.fin();

    match resultado {
        Ok((validas, error)) => {
            for (id, texto) in &validas {
                let (d, s) = posiciones[*id];
                veredicto.dms[d].servidores[s].nota = Some(texto.clone());
            }
            println!("  Redacción de notas (Claude Code, {}): {} de {total} notas reescritas.", redaccion::MODELO, validas.len());
            if let Some(error) = error {
                println!("  Redacción de notas: {error}. Las demás se quedan con el texto fijo.");
            }
        }
        Err(_) => println!("  Redacción de notas: no se pudo ejecutar la redacción. Se quedan con el texto fijo."),
    }
}

/// «Cargas de noche» del backend: de cada servidor, si corre antes o después de medianoche. Sin sesión, sin cuenta o con
/// un error el mapa queda vacío, y un servidor con la FechaFinOP del día hábil anterior vale 5 porque no se puede
/// comprobar que corra antes de medianoche.
async fn programacion_de_medianoche(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    identificador: &str,
    servidores: &[&str],
) -> BTreeMap<String, ProgramacionDeCarga> {
    const SIN_DATO: &str = "los servidores con FechaFinOP del día hábil anterior valdrán 5";
    let Some(sesion) = backend else {
        println!("  Aviso: sin sesión con el backend no hay dato de «Cargas de noche»; {SIN_DATO}.");
        return BTreeMap::new();
    };
    let Some(cuenta) = resolver_cuenta_del_backend(identificador, &sesion.cuentas) else {
        println!("  Aviso: no hay cuenta del backend para «{identificador}»; sin «Cargas de noche», {SIN_DATO}.");
        return BTreeMap::new();
    };
    match sesion.cargas_de_noche(http).await {
        Ok(cargas) => {
            let programacion = programacion_de_los_servidores(&cargas, &cuenta, servidores.iter().copied());
            println!(
                "  Cargas de noche: {} de {} servidores con programación en el backend.",
                programacion.len(),
                servidores.len()
            );
            programacion
        }
        Err(error) => {
            println!("  Aviso: no se pudieron leer las «Cargas de noche» del backend ({error}); {SIN_DATO}.");
            BTreeMap::new()
        }
    }
}

/// Manda el cubo evaluado al backend DCA (`POST /api/load-evaluations/agent`). El backend no
/// duplica: si ya hay una evaluación de ese día, cliente y cubo, la actualiza.
/// `ENVIAR_EVALUACIONES=no` lo apaga (el JSON se guarda igual).
async fn enviar_al_backend(http: &Client, backend: Option<&SesionDelBackend>, archivo: &salida::ArchivoDelCliente) {
    let _paso = traza::paso("Cierre · enviar la evaluación al backend DCA");
    if !backend::envio_de_evaluaciones::envio_activado() {
        println!("  Backend: envío apagado (ENVIAR_EVALUACIONES).");
        return;
    }
    let Some(sesion) = backend else {
        println!("  Backend: sin sesión; la evaluación quedó solo en el JSON.");
        return;
    };
    let cuenta = resolver_cuenta_del_backend(&archivo.cliente, &sesion.cuentas);
    match sesion
        .enviar_evaluacion(http, &archivo.cliente, cuenta.as_deref(), &archivo.cubo)
        .await
    {
        Ok(guardada) => {
            println!(
                "  Backend: {} evaluaciones guardadas (una por DMS) del cliente «{}», {} criterios (con o sin nota):",
                guardada.evaluaciones.len(),
                guardada.cliente,
                guardada.criterios_guardados.len()
            );
            for evaluacion in &guardada.evaluaciones {
                let accion = if evaluacion.creada { "creada" } else { "actualizada" };
                let general = evaluacion
                    .scores
                    .overall
                    .map(|nota| format!("{nota:.2}"))
                    .unwrap_or_else(|| "—".to_string());
                println!(
                    "    - DMS {} · {accion} (id {}) · general {general} / 10",
                    evaluacion.dms.as_deref().unwrap_or("(sin DMS)"),
                    evaluacion.identificador
                );
            }
            // Lo que no coincidió letra por letra con un DMS del cliente: así se audita a qué DMS lo mandó el backend.
            for ubicacion in guardada
                .ubicacion_de_dms
                .iter()
                .filter(|u| u.dms.is_some() && u.method.as_deref() != Some("exact"))
            {
                println!(
                    "  DMS «{}» ubicado en «{}» (por {}).",
                    ubicacion.nombre_del_agente,
                    ubicacion.dms.as_deref().unwrap_or("?"),
                    backend::envio_de_evaluaciones::descripcion_del_metodo(ubicacion.method.as_deref())
                );
            }
            if !guardada.dms_sin_ubicar.is_empty() {
                println!(
                    "  Aviso: no se pudo ubicar en ningún DMS del cliente (quedó sin DMS): {}.",
                    guardada.dms_sin_ubicar.join(", ")
                );
            }
            if !guardada.criterios_sin_columna.is_empty() {
                println!(
                    "  Aviso: sin columna de nota en el backend (solo se guardó su detalle): {}.",
                    guardada.criterios_sin_columna.join(", ")
                );
            }
            if !guardada.detalle_guardado {
                println!("  Aviso: el backend aún no tiene la tabla del detalle por criterio; solo guardó las notas.");
            }
        }
        Err(error) => println!("  Backend: no se pudo enviar la evaluación: {error}"),
    }
}

/// Criterio de prefijos (6.1 de la rúbrica): los clientes del mes de cada servidor (unidades distintas de cero,
/// del periodo evaluado) deben traer prefijo en su clave. Por servidor, todo o nada: 10 si todos lo traen, 5 si alguno no.
async fn evaluar_prefijos(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    identificador: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let formato = venta_autos::prefijos_claves::formato_de_cliente(identificador);
    let clientes = venta_autos::prefijos_claves::datos::clientes_con_clave(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
        identificador,
        formato,
    )
    .await?;
    avisar_si_incompleta("prefijos", clientes.completa);
    if !clientes.sin_ubicar.is_empty() {
        println!(
            "  Aviso: {} nombres de clientes no se encontraron en el catálogo y no entran en la evaluación de prefijos (ej.: {}).",
            clientes.sin_ubicar.len(),
            clientes.sin_ubicar.iter().take(5).cloned().collect::<Vec<_>>().join(", ")
        );
    }

    let veredicto = venta_autos::prefijos_claves::prefijos(&clientes.filas, formato, dms_de);
    println!(
        "  Clientes › Prefijos de clave ({} clientes del mes, desde {}):",
        clientes.clientes_del_mes, desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {}", dms.dms, nota_o_sin_nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {} · {}", servidor.servidor, nota_o_sin_nota(servidor.calificacion), servidor.nota);
        }
    }
    println!(
        "  Calificación de prefijos: {} (promedio de DMS con nota; por servidor 10 o 5)",
        match veredicto.calificacion {
            Some(nota) => format!("{nota:.2} / 10"),
            None => "sin nota".to_string(),
        }
    );
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_prefijos(&veredicto);
    if !clientes.completa {
        salida::marcar_lectura_incompleta(&mut criterio, "prefijos");
    }
    Ok(criterio)
}

/// Un criterio que no se pudo leer no tumba al cliente: queda sin nota y el motivo dice qué falló.
fn sin_evaluar(criterio: &str, error: &str) -> CriterioDelArchivo {
    println!("  {criterio}: no se pudo evaluar; queda sin nota y el resto del cliente sigue. Motivo: {error}");
    CriterioDelArchivo {
        criterio: criterio.to_string(),
        calificacion: None,
        motivo: format!("No se pudo evaluar: {error}."),
        regla: "Criterio no evaluado: la lectura de Artus falló.".to_string(),
        tiempo_ms: None,
        tiempo_de_evaluacion: None,
        dms: Vec::new(),
    }
}

/// Servidores del DMS sin información en el mes en curso. No se califican y no hay fecha que anotar: ya se leyó todo el mes.
fn sin_informacion_en_la_ventana(
    con_informacion: &BTreeSet<String>,
    dms_de: &BTreeMap<String, String>,
) -> Vec<SinInformacion> {
    dms_de
        .iter()
        .filter(|(servidor, _)| !con_informacion.contains(*servidor))
        .map(|(servidor, dms)| SinInformacion { servidor: servidor.clone(), dms: dms.clone(), ultimo_dia: None })
        .collect()
}

/// La nota con dos decimales, o «sin nota» si no la hay.
fn nota_o_sin_nota(nota: Option<f64>) -> String {
    match nota {
        Some(valor) => format!("{}", Nota(valor)),
        None => "sin nota".to_string(),
    }
}

/// Criterio de formato de datos: solo los campos FECHA, que deben ser una fecha válida o 1900-01-01.
#[allow(clippy::too_many_arguments)]
async fn evaluar_formato(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
    nombres: &[(String, String)],
) -> Result<CriterioDelArchivo, String> {
    use venta_autos::formato_datos::{Campo, datos};

    // Solo los campos de fecha: el criterio no revisa los demás.
    let campos: Vec<Campo> = nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor)
        .map(|(slug, nombre)| Campo {
            slug: slug.clone(),
            nombre: nombre.clone(),
        })
        .filter(|campo| venta_autos::formato_datos::es_campo_de_fecha(campo))
        .collect();
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (observaciones, incompletos, peticiones) = datos::observaciones(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        &campos,
        desde,
        hasta,
    )
    .await?;

    let veredicto = venta_autos::formato_datos::formato_de_datos(&observaciones, dms_de);
    println!(
        "  Venta Autos › Formato de datos ({} campos, {} observaciones, {} peticiones, desde {}):",
        campos.len(),
        observaciones.len(),
        peticiones,
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    if !incompletos.is_empty() {
        println!("  Campos incompletos (tope de 5000 filas): {}", incompletos.join(", "));
    }
    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_formato(&veredicto);
    if !incompletos.is_empty() {
        salida::marcar_lectura_incompleta(&mut criterio, "formato de datos");
    }
    Ok(criterio)
}

/// Homologación y nulos. Cada uno lee lo suyo: la lectura de nulos (9 dimensiones) es
/// la que más se corta en Artus, y compartirla hacía que homologación perdiera filas.
/// Si una lectura queda incompleta, se avisa.
async fn evaluar_homologacion_y_nulls(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<(CriterioDelArchivo, CriterioDelArchivo), String> {
    let (desde, hasta) = calendario::periodo_evaluado(hoy);

    let mut slugs_de_homologacion: Vec<&str> = vec![dimension_de_servidor];
    slugs_de_homologacion.extend(homologacion::DIMENSIONES.iter().map(|(slug, _)| *slug));
    slugs_de_homologacion.extend(homologacion::CONTEXTO.iter().map(|(slug, _)| *slug));
    let (filas_de_homologacion, homologacion_completa) =
        homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs_de_homologacion, desde, hasta).await?;
    avisar_si_incompleta("homologación", homologacion_completa);
    let mut criterio_homologacion = imprimir_homologacion(&filas_de_homologacion, desde, dms_de);
    if !homologacion_completa {
        salida::marcar_lectura_incompleta(&mut criterio_homologacion, "homologación");
    }

    let mut slugs_de_nulls: Vec<&str> = vec![dimension_de_servidor];
    slugs_de_nulls.extend(venta_autos::nulls_na_vacios::DIMENSIONES.iter().map(|(slug, _)| *slug));
    slugs_de_nulls.extend(venta_autos::nulls_na_vacios::CONTEXTO.iter().map(|(slug, _)| *slug));
    let (filas_de_nulls, nulls_completa) =
        homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs_de_nulls, desde, hasta).await?;
    avisar_si_incompleta("nulos", nulls_completa);
    let mut criterio_nulls = imprimir_nulls(&filas_de_nulls, desde, dms_de, &[]);
    if !nulls_completa {
        salida::marcar_lectura_incompleta(&mut criterio_nulls, "nulos");
    }

    Ok((criterio_homologacion, criterio_nulls))
}

/// Avisa cuando Artus cortó una lectura y no se pudo completar: el resultado de ese
/// criterio puede no incluir todas las fallas.
fn avisar_si_incompleta(criterio: &str, completa: bool) {
    if !completa {
        println!("  Aviso: la lectura de {criterio} quedó incompleta (Artus corta en 5000 filas); pueden faltar datos.");
    }
}

/// Textos de las notas de Nulls en Venta Autos y Venta Servicio y Refacciones, que además tienen valores permitidos.
const TEXTOS_CON_VALORES_PERMITIDOS: (&str, &str) = ("nulos, *NA, vacíos o valores no permitidos", "nulos, *NA ni vacíos");

/// Lo que leyeron Formato de datos (fechas) e Información negativa o positiva (tipo de movimiento) de Venta Autos, para
/// sumarlo a Nulls. La bandera dice si lo que el cubo trae llegó completo.
fn lo_leido_por_otros_criterios_de_venta(
    almacen: &almacen_temporal::AlmacenTemporal,
    hay_tipo_de_movimiento: bool,
) -> (Vec<inventario_autos::nulos::CampoAdicional>, bool) {
    #[derive(serde::Deserialize)]
    struct Formato {
        observaciones: Vec<venta_autos::formato_datos::Observacion>,
        incompletos: Vec<String>,
    }
    #[derive(serde::Deserialize)]
    struct Movimientos {
        filas: Vec<venta_autos::informacion_negativa_positiva::FilaDeMovimiento>,
        completa: bool,
    }

    let mut leido = Vec::new();
    let mut completo = true;
    let json_de = |nombre: &str| almacen.leer_json(nombre).ok().filter(|ds| ds.extra.is_none()).map(|ds| ds.json);
    match json_de("formato").and_then(|json| serde_json::from_str::<Formato>(&json).ok()) {
        Some(formato) => {
            completo &= formato.incompletos.is_empty();
            for observacion in &formato.observaciones {
                inventario_autos::nulos::anotar(&mut leido, &observacion.campo.nombre, Some(&observacion.servidor), observacion.valor.as_deref(), 0.0);
            }
        }
        None => completo = false,
    }
    match json_de("negativa_positiva").and_then(|json| serde_json::from_str::<Movimientos>(&json).ok()) {
        Some(movimientos) => {
            completo &= movimientos.completa;
            for fila in movimientos.filas.iter().filter(|fila| fila.unidades.abs() > 1e-9) {
                inventario_autos::nulos::anotar(&mut leido, "Tipo de movimiento", fila.servidor.as_deref(), fila.tipo_de_movimiento.as_deref(), fila.unidades);
            }
        }
        None => completo &= !hay_tipo_de_movimiento,
    }
    (leido, completo)
}

/// Imprime y arma el criterio de nulos, NA o vacíos a partir de filas ya leídas. `otros` es lo que leyeron los demás
/// criterios: el de Nulls abarca todo lo que se usa en la evaluación.
fn imprimir_nulls(
    filas: &[Vec<Option<String>>],
    desde: NaiveDate,
    dms_de: &BTreeMap<String, String>,
    otros: &[inventario_autos::nulos::CampoAdicional],
) -> CriterioDelArchivo {
    let mut veredicto = venta_autos::nulls_na_vacios::nulls_na_vacios(filas, dms_de);
    // El VIN lo usan Homologación e Información duplicada; aquí llega como contexto en las mismas filas.
    let columna_vin = venta_autos::nulls_na_vacios::DIMENSIONES.len() + 1;
    let columna_unidades = columna_vin + venta_autos::nulls_na_vacios::CONTEXTO.len();
    let mut leido = Vec::new();
    for fila in filas {
        let unidades = venta_autos::homologacion::unidades_de_fila(fila, columna_unidades).unwrap_or(0.0);
        let servidor = venta_autos::homologacion::celda(fila, 0);
        let vin = venta_autos::homologacion::celda(fila, columna_vin);
        inventario_autos::nulos::anotar(&mut leido, "VIN", servidor, vin, unidades);
    }
    leido.extend_from_slice(otros);
    inventario_autos::nulos::sumar_campos(&mut veredicto, &leido, dms_de, TEXTOS_CON_VALORES_PERMITIDOS);
    println!("  Venta Autos › Nulls, NA o vacíos ({} filas, desde {}):", filas.len(), desde);
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de nulls, NA o vacíos: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    salida::criterio_de_nulls(&veredicto)
}

/// Criterio de información negativa o positiva: cancelaciones ≤ 10 % por compañía, mes actual.
async fn evaluar_negativa_o_positiva(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = venta_autos::informacion_negativa_positiva::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;
    avisar_si_incompleta("negativa o positiva", completa);

    let veredicto = venta_autos::informacion_negativa_positiva::negativa_o_positiva(&filas, dms_de);
    println!(
        "  Venta Autos › Información negativa o positiva ({} filas, desde {}):",
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            let fallan: Vec<&str> = servidor
                .companias
                .iter()
                .filter(|c| !c.cumple)
                .map(|c| c.compania.as_str())
                .collect();
            let detalle = if fallan.is_empty() { "cumple".to_string() } else { format!("fuera de 10%: {}", fallan.join(", ")) };
            println!("      - {}: {:.2} · {detalle}", servidor.servidor, Nota(servidor.calificacion));
        }
    }
    println!("  Calificación de negativa o positiva: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_negativa_o_positiva(&veredicto);
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "negativa o positiva");
    }
    Ok(criterio)
}

/// Criterio de información duplicada: VIN + sucursal + compañía sin Intercambio, mes actual.
async fn evaluar_duplicados(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    let (desde, hasta) = calendario::periodo_evaluado(hoy);
    let (filas, completa) = venta_autos::informacion_duplicada::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;
    avisar_si_incompleta("duplicados", completa);

    let veredicto = venta_autos::informacion_duplicada::duplicados(&filas, dms_de);
    println!(
        "  Venta Autos › Información duplicada ({} filas, desde {}):",
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de duplicados: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    let mut criterio = salida::criterio_de_duplicados(&veredicto);
    if !completa {
        salida::marcar_lectura_incompleta(&mut criterio, "duplicados");
    }
    Ok(criterio)
}

/// Imprime y arma el criterio de homologación a partir de filas ya leídas.
fn imprimir_homologacion(
    filas: &[Vec<Option<String>>],
    desde: NaiveDate,
    dms_de: &BTreeMap<String, String>,
) -> CriterioDelArchivo {
    let veredicto = homologacion::homologacion(filas, dms_de);
    println!("  Venta Autos › Homologación ({} filas, desde {}):", veredicto.filas_evaluadas, desde);
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, Nota(dms.calificacion));
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, Nota(servidor.calificacion), servidor.nota);
        }
    }
    println!("  Calificación de homologación: {:.2} / 10 (promedio de DMS)", Nota(veredicto.calificacion));
    println!("  {}", veredicto.motivo);
    salida::criterio_de_homologacion(&veredicto)
}

/// Servidor → DMS según el backend. Si la cuenta no se resuelve o el backend no
/// responde, el mapa queda vacío y el DMS se muestra como «(sin DMS)».
async fn dms_de_cada_servidor(
    http: &Client,
    backend: Option<&SesionDelBackend>,
    identificador: &str,
) -> BTreeMap<String, String> {
    let mut paso = traza::paso("DMS de cada servidor (backend DCA)");
    let Some(sesion) = backend else {
        return BTreeMap::new();
    };
    let Some(cuenta) = resolver_cuenta_del_backend(identificador, &sesion.cuentas) else {
        println!("  Cuenta backend: no encontrada para «{identificador}».");
        return BTreeMap::new();
    };
    println!("  Cuenta backend: {cuenta}");

    // El DMS de cada servidor casi no cambia: se reutiliza hasta 7 días y se evita
    // leer el monitor y el detalle de cada ejecución (unas 26 peticiones por cliente).
    // Versión 5: el mapa guarda el DMS y el equipo de cada servidor y busca también en los cubos de Objetivos y Lealtad, donde
    // están las compañías como «Grupo ACASA» (ERP «DCA TXT»). Los cachés anteriores se ignoran.
    let nombre_de_cache = format!("dms5_{cuenta}");
    if let Some(guardado) = cache::leer(&nombre_de_cache, VIGENCIA_DE_DMS) {
        if let Ok(mapa) = serde_json::from_str::<BTreeMap<String, backend::ServidorDelBackend>>(&guardado) {
            println!("  DMS: tomados del caché (vigencia de 7 días).");
            paso.detalle(format!("del caché en disco, {} servidores", mapa.len()));
            return dms_del_mapa(&mapa);
        }
    }

    paso.detalle("consultado al backend (no había caché vigente)");
    // Ruta rápida: sin consultar el monitor (opciones y «Cargas de noche», que se leen una vez por corrida). Solo si «Cargas
    // de noche» falla se usa el monitor, que es lento.
    let resultado = match sesion.dms_rapido(http, &cuenta).await {
        Ok((mapa, pendientes)) => {
            // Lo que no se resolvió (`*NA`, «Sin DMS», servidores de otros cubos) tampoco lo daba el monitor: sin DMS.
            if !pendientes.is_empty() {
                paso.detalle(format!("{} servidores sin DMS en el backend", pendientes.len()));
            }
            Ok(mapa)
        }
        // Sin «Cargas de noche» se usa el monitor completo.
        Err(_) => sesion.dms_de_los_servidores(http, &cuenta, &[]).await,
    };
    match resultado {
        Ok(mapa) => {
            // Un mapa vacío no se guarda: puede ser un fallo pasajero.
            if !mapa.is_empty() {
                if let Ok(texto) = serde_json::to_string(&mapa) {
                    cache::guardar(&nombre_de_cache, &texto);
                }
            }
            dms_del_mapa(&mapa)
        }
        Err(error) => {
            println!("  Aviso: no se pudieron leer los DMS de los servidores: {error}");
            BTreeMap::new()
        }
    }
}

fn dms_del_mapa(mapa: &BTreeMap<String, backend::ServidorDelBackend>) -> BTreeMap<String, String> {
    mapa.iter().map(|(servidor, datos)| (servidor.clone(), datos.dms.clone())).collect()
}
