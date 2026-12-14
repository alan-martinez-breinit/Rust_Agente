mod almacen_temporal;
mod artus;
mod auth;
mod backend;
mod cache;
mod calendario;
mod cxc;
mod finanzas;
mod inventario_autos;
mod inventario_refacciones;
mod lealtad_predictivo;
mod lectura;
mod objetivo_autos;
mod objetivo_servicios;
mod red;
mod salida;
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
use backend::resolucion_de_cuenta::resolver_cuenta_del_backend;
use salida::CriterioDelArchivo;
use venta_autos::homologacion;
use venta_autos::informacion_actualizada::{
    ServidorObservado, SinInformacion, informacion_actualizada_con_sin_informacion,
};

use almacen_temporal::{AlmacenTemporal, DatasetFilas};

fn con_tiempo(mut criterio: CriterioDelArchivo, ms: u128) -> CriterioDelArchivo {
    criterio.tiempo_ms = Some(ms);
    criterio.tiempo_de_evaluacion = Some(salida::formato_de_tiempo(std::time::Duration::from_millis(ms.min(u64::MAX as u128) as u64)));
    criterio
}


/// Agente de usuario de navegador: algunos servidores rechazan peticiones sin él.
const AGENTE_DE_USUARIO: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

/// Vigencia del caché del DMS por servidor: casi no cambia.
const VIGENCIA_DE_DMS: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// Días hacia atrás que se consultan desde el día hábil anterior.
const DIAS_HACIA_ATRAS: u64 = 31;

#[tokio::main]
async fn main() {
    dotenv().ok();

    let http = Client::builder()
        .user_agent(AGENTE_DE_USUARIO)
        .build()
        .expect("no se pudo construir el cliente HTTP");

    let clientes = seleccionar_clientes(auth::credenciales_desde_el_entorno());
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
    println!("Hoy: {hoy} · día hábil anterior (esperado): {fecha_esperada}\n");

    for cliente in &clientes {
        println!("== {} ==", cliente.identificador);
        if let Err(error) = evaluar_cliente(&http, backend.as_ref(), cliente, hoy, fecha_esperada).await {
            println!("  ERROR: {error}");
        }
        println!();
    }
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
    let desde_actualizada = fecha_esperada - Days::new(DIAS_HACIA_ATRAS);
    let hasta_actualizada = hoy + Days::new(1);
    let desde_mes = homologacion::datos::primer_dia_del_mes(hoy);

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

    use venta_autos::formato_datos::{Campo as CampoFormatoDato, datos as datos_formato};
    let campos_fecha: Vec<CampoFormatoDato> = esquema
        .nombres_de_dimensiones
        .iter()
        .filter(|(slug, _)| slug != &dimension)
        .map(|(slug, nombre)| CampoFormatoDato { slug: slug.clone(), nombre: nombre.clone() })
        .filter(|campo| venta_autos::formato_datos::es_campo_de_fecha(campo))
        .collect();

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
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("duplicados", venta_autos::informacion_duplicada::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hoy)); println!("  extracción duplicados: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("negativa_positiva", venta_autos::informacion_negativa_positiva::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hoy)); println!("  extracción negativa_positiva: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r = if faltan_h.is_empty() { reintentar!("homologación", homologacion::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &slugs_h_ref, desde_mes, hoy)) } else { Err(format!("al cubo le faltan dimensiones: {}", faltan_h.join(", "))) }; println!("  extracción homologacion: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r = if faltan_n.is_empty() { reintentar!("nulls", homologacion::datos::filas(http, &cliente.direccion_api, &token, esquema.clave, &slugs_n_ref, desde_mes, hoy)) } else { Err(format!("al cubo le faltan dimensiones: {}", faltan_n.join(", "))) }; println!("  extracción nulls: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("prefijos", venta_autos::prefijos_claves::datos::clientes_con_clave(http, &cliente.direccion_api, &token, esquema.clave, &dimension, desde_mes, hoy, &cliente.identificador, formato_prefijos)); println!("  extracción prefijos: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
        async { let t=std::time::Instant::now(); let p=red::peticiones(); let r=reintentar!("formato", datos_formato::observaciones(http, &cliente.direccion_api, &token, esquema.clave, &dimension, &campos_fecha, desde_mes, hoy)); println!("  extracción formato: {} ms ({} req)", t.elapsed().as_millis(), red::peticiones().saturating_sub(p)); r },
    );
    let _ = p0;

    let por_servidor = res_por_servidor?;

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
    let sin_informacion = sin_informacion_en_la_ventana(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        &dimension,
        fecha_esperada,
        hoy,
        &con_informacion,
        &dms_de,
    )
    .await
    .unwrap_or_else(|error| {
        println!("  Aviso: no se pudo buscar la última fecha de los servidores sin información: {error}");
        Vec::new()
    });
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
    println!("  Calificación del criterio: {:.2} / 10 (todo o nada: 10 si todos llegan al día; 0 si uno no llega)", veredicto.calificacion);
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
                    for dms in &ver_dup.dms { println!("    DMS {} -> {:.2}", dms.dms, dms.calificacion);
                        for servidor in &dms.servidores { println!("      - {}: {:.2} -> {}", servidor.servidor, servidor.calificacion, servidor.nota); } }
                    println!("  Calificación de duplicados: {:.2} / 10 (promedio de DMS)", ver_dup.calificacion);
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
    let criterio_nulls = if let Ok(ds_err) = almacen.leer_json("nulls_err") {
        con_tiempo(sin_evaluar("Nulls, NA o vacíos", ds_err.extra.as_deref().unwrap_or("error en extracción")), t.elapsed().as_millis())
    } else {
        match almacen.leer_filas("nulls") {
            Ok(ds_nulls) => {
                avisar_si_incompleta("nulos", ds_nulls.completa);
                let mut c = imprimir_nulls(&ds_nulls.filas, desde_mes, &dms_de);
                if !ds_nulls.completa { salida::marcar_lectura_incompleta(&mut c, "nulos"); }
                con_tiempo(c, t.elapsed().as_millis())
            }
            Err(e) => con_tiempo(sin_evaluar("Nulls, NA o vacíos", &e), t.elapsed().as_millis()),
        }
    };

    // Prefijos
    let t = std::time::Instant::now();
    let criterio_prefijos = match almacen.leer_json("prefijos") {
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
    };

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
                        println!("    DMS {} -> {:.2}", dms.dms, dms.calificacion);
                        for servidor in &dms.servidores {
                            println!("      - {}: {:.2} -> {}", servidor.servidor, servidor.calificacion, servidor.nota);
                        }
                    }
                    if !tmp.incompletos.is_empty() {
                        println!("  Campos incompletos (tope de 5000 filas): {}", tmp.incompletos.join(", "));
                    }
                    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", ver.calificacion);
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
                    for dms in &ver_neg.dms { println!("    DMS {} -> {:.2}", dms.dms, dms.calificacion);
                        for servidor in &dms.servidores {
                            let fallan: Vec<&str> = servidor.companias.iter().filter(|c| !c.cumple).map(|c| c.compania.as_str()).collect();
                            let detalle = if fallan.is_empty() { "cumple".to_string() } else { format!("fuera de 10%: {}", fallan.join(", ")) };
                            println!("      - {}: {:.2} -> {detalle}", servidor.servidor, servidor.calificacion);
                        } }
                    println!("  Calificación de negativa o positiva: {:.2} / 10 (promedio de DMS)", ver_neg.calificacion);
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
        criterio_prefijos,
    ];
    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let agregados = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if agregados > 0 {
        println!("  Sin registros en el mes: {agregados} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }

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

    // Limpiar BD temporal
    let ruta_bd = almacen.ruta().to_path_buf();
    match almacen.borrar() {
        Ok(_) => println!("  BD temporal eliminada: {}", ruta_bd.display()),
        Err(e) => println!("  Aviso: no se pudo eliminar BD temporal {}: {e}", ruta_bd.display()),
    }

    enviar_al_backend(http, backend, &archivo).await;
    Ok(())
}

/// Manda el cubo evaluado al backend DCA (`POST /api/load-evaluations/agent`). El backend no
/// duplica: si ya hay una evaluación de ese día, cliente y cubo, la actualiza.
/// `ENVIAR_EVALUACIONES=no` lo apaga (el JSON se guarda igual).
async fn enviar_al_backend(http: &Client, backend: Option<&SesionDelBackend>, archivo: &salida::ArchivoDelCliente) {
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
                "  Backend: {} evaluaciones guardadas (una por DMS) del cliente «{}», {} criterios con nota:",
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
/// del día 1 a hoy) deben traer prefijo en su clave. Por servidor, todo o nada: 10 si todos lo traen, 5 si alguno no.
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
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let formato = venta_autos::prefijos_claves::formato_de_cliente(identificador);
    let clientes = venta_autos::prefijos_claves::datos::clientes_con_clave(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hoy,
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

/// Días hacia atrás para buscar la última fecha con información de un servidor sin datos en la ventana.
const DIAS_PARA_ULTIMA_FECHA: u64 = 366;

/// Servidores del DMS sin información en la ventana de revisión. No se califican: solo se busca su última fecha
/// de información (en el último año) para anotarla en su nota.
#[allow(clippy::too_many_arguments)]
async fn sin_informacion_en_la_ventana(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    dimension_de_servidor: &str,
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
    con_informacion: &BTreeSet<String>,
    dms_de: &BTreeMap<String, String>,
) -> Result<Vec<SinInformacion>, String> {
    let faltantes: Vec<(&String, &String)> = dms_de
        .iter()
        .filter(|(servidor, _)| !con_informacion.contains(*servidor))
        .collect();
    if faltantes.is_empty() {
        return Ok(Vec::new());
    }
    let desde = fecha_esperada - Days::new(DIAS_PARA_ULTIMA_FECHA);
    let hasta = hoy + Days::new(1);
    let historia = artus::dias_por_servidor(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;
    Ok(faltantes
        .into_iter()
        .map(|(servidor, dms)| SinInformacion {
            servidor: servidor.clone(),
            dms: dms.clone(),
            ultimo_dia: historia
                .get(servidor)
                .and_then(|actividad| actividad.dias.iter().filter_map(|dia| calendario::leer_dia(dia)).max()),
        })
        .collect())
}

/// La nota con dos decimales, o «sin nota» si no la hay.
fn nota_o_sin_nota(nota: Option<f64>) -> String {
    match nota {
        Some(valor) => format!("{valor:.2}"),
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
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let (observaciones, incompletos, peticiones) = datos::observaciones(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        &campos,
        desde,
        hoy,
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
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
    if !incompletos.is_empty() {
        println!("  Campos incompletos (tope de 5000 filas): {}", incompletos.join(", "));
    }
    println!("  Calificación de formato de datos: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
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
    let desde = homologacion::datos::primer_dia_del_mes(hoy);

    let mut slugs_de_homologacion: Vec<&str> = vec![dimension_de_servidor];
    slugs_de_homologacion.extend(homologacion::DIMENSIONES.iter().map(|(slug, _)| *slug));
    slugs_de_homologacion.extend(homologacion::CONTEXTO.iter().map(|(slug, _)| *slug));
    let (filas_de_homologacion, homologacion_completa) =
        homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs_de_homologacion, desde, hoy).await?;
    avisar_si_incompleta("homologación", homologacion_completa);
    let mut criterio_homologacion = imprimir_homologacion(&filas_de_homologacion, desde, dms_de);
    if !homologacion_completa {
        salida::marcar_lectura_incompleta(&mut criterio_homologacion, "homologación");
    }

    let mut slugs_de_nulls: Vec<&str> = vec![dimension_de_servidor];
    slugs_de_nulls.extend(venta_autos::nulls_na_vacios::DIMENSIONES.iter().map(|(slug, _)| *slug));
    slugs_de_nulls.extend(venta_autos::nulls_na_vacios::CONTEXTO.iter().map(|(slug, _)| *slug));
    let (filas_de_nulls, nulls_completa) =
        homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs_de_nulls, desde, hoy).await?;
    avisar_si_incompleta("nulos", nulls_completa);
    let mut criterio_nulls = imprimir_nulls(&filas_de_nulls, desde, dms_de);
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

/// Imprime y arma el criterio de nulos, NA o vacíos a partir de filas ya leídas.
fn imprimir_nulls(
    filas: &[Vec<Option<String>>],
    desde: NaiveDate,
    dms_de: &BTreeMap<String, String>,
) -> CriterioDelArchivo {
    let veredicto = venta_autos::nulls_na_vacios::nulls_na_vacios(filas, dms_de);
    println!("  Venta Autos › Nulls, NA o vacíos ({} filas, desde {}):", filas.len(), desde);
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
    println!("  Calificación de nulls, NA o vacíos: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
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
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let (filas, completa) = venta_autos::informacion_negativa_positiva::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hoy,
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
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            let fallan: Vec<&str> = servidor
                .companias
                .iter()
                .filter(|c| !c.cumple)
                .map(|c| c.compania.as_str())
                .collect();
            let detalle = if fallan.is_empty() { "cumple".to_string() } else { format!("fuera de 10%: {}", fallan.join(", ")) };
            println!("      - {}: {:.2} · {detalle}", servidor.servidor, servidor.calificacion);
        }
    }
    println!("  Calificación de negativa o positiva: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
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
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let (filas, completa) = venta_autos::informacion_duplicada::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hoy,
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
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
    println!("  Calificación de duplicados: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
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
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            println!("      - {}: {:.2} · {}", servidor.servidor, servidor.calificacion, servidor.nota);
        }
    }
    println!("  Calificación de homologación: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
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
    let nombre_de_cache = format!("dms_{cuenta}");
    if let Some(guardado) = cache::leer(&nombre_de_cache, VIGENCIA_DE_DMS) {
        if let Ok(mapa) = serde_json::from_str::<BTreeMap<String, String>>(&guardado) {
            println!("  DMS: tomados del caché (vigencia de 7 días).");
            return mapa;
        }
    }

    match sesion.dms_de_los_servidores(http, &cuenta).await {
        Ok(mapa) => {
            // Un mapa vacío no se guarda: puede ser un fallo pasajero.
            if !mapa.is_empty() {
                if let Ok(texto) = serde_json::to_string(&mapa) {
                    cache::guardar(&nombre_de_cache, &texto);
                }
            }
            mapa
        }
        Err(error) => {
            println!("  Aviso: no se pudieron leer los DMS de los servidores: {error}");
            BTreeMap::new()
        }
    }
}
