mod artus;
mod auth;
mod backend;
mod calendario;
mod salida;
mod venta_autos;

use std::collections::BTreeMap;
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
use venta_autos::informacion_actualizada::{ServidorObservado, informacion_actualizada};

/// Agente de usuario de navegador: algunos servidores rechazan peticiones sin él.
const AGENTE_DE_USUARIO: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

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
    let token = cliente.iniciar_sesion(http).await?;
    println!("  Sesión iniciada.");

    let catalogo = artus::catalogo(http, &cliente.direccion_api, &token).await?;
    let cubos = artus::extraer_cubos(&catalogo);
    println!("  Cubos ({}):", cubos.len());
    for cubo in &cubos {
        println!("    - {} (clave {}, slug {})", cubo.nombre, cubo.clave, cubo.slug);
    }

    if !cubos.iter().any(|cubo| cubo.nombre == NOMBRE_DEL_CUBO) {
        println!("  No tiene el cubo «Venta Autos»; no hay nada que evaluar.");
        return Ok(());
    }

    let Some(esquema) = artus::esquema_venta_autos(http, &cliente.direccion_api, &token).await?
    else {
        return Err("el catálogo trae «Venta Autos» pero el esquema no responde con el cubo".into());
    };
    let dimension = esquema
        .dimension_de_servidor()
        .ok_or("el cubo no tiene una dimensión de servidor (servidor/company/servidores)")?
        .to_string();
    for requerido in [artus::DIMENSION_DEL_DIA, artus::INDICADOR_DE_UNIDADES] {
        let existe = esquema.dimensiones.iter().any(|d| d == requerido)
            || esquema.indicadores.iter().any(|i| i == requerido);
        if !existe {
            return Err(format!("al cubo le falta «{requerido}»"));
        }
    }

    // Criterio 1: información actualizada.
    let desde = fecha_esperada - Days::new(DIAS_HACIA_ATRAS);
    let hasta = hoy + Days::new(1);
    let por_servidor = artus::dias_por_servidor(
        http,
        &cliente.direccion_api,
        &token,
        esquema.clave,
        &dimension,
        desde,
        hasta,
    )
    .await?;

    let dms_de = dms_de_cada_servidor(http, backend, &cliente.identificador).await;

    let observados: Vec<ServidorObservado> = por_servidor
        .into_iter()
        .map(|(servidor, dias)| {
            let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| "(sin DMS)".to_string());
            ServidorObservado { servidor, dias, dms }
        })
        .collect();
    let veredicto = informacion_actualizada(&observados, fecha_esperada);

    println!("  Venta Autos › Información actualizada (dimensión «{dimension}»):");
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            let ultimo = servidor
                .ultimo_dia
                .map(|dia| dia.format("%Y/%m/%d").to_string())
                .unwrap_or_else(|| "sin fecha válida".to_string());
            let estado = if servidor.al_dia { "al día" } else { "ATRASADO" };
            println!("      - {}: último día {ultimo} · {estado} · {:.0}", servidor.servidor, servidor.calificacion);
        }
    }
    println!("  Calificación del criterio: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
    println!("  {}", veredicto.motivo);
    let criterio_informacion = salida::criterio_de_informacion(&veredicto);

    // Criterio 2: homologación.
    let criterio_homologacion = evaluar_homologacion(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &dms_de,
    )
    .await?;

    // Un solo archivo: cliente → cubo → criterios.
    // Criterio 3: información duplicada.
    let criterio_duplicados =
        evaluar_duplicados(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de).await?;
    // Criterio 5: nulls, NA o vacíos.
    let criterio_nulls = evaluar_nulls(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de).await?;
    // Criterio 4: información negativa o positiva.
    let criterio_negativa =
        evaluar_negativa_o_positiva(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de)
            .await?;
    let cubo = salida::cubo(
        "Venta Autos",
        hoy,
        fecha_esperada,
        vec![criterio_informacion, criterio_homologacion, criterio_duplicados, criterio_negativa, criterio_nulls],
    );
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        cubo,
    };
    let ruta = salida::guardar(&cliente.identificador, &archivo)?;
    println!("  JSON: {}", ruta.display());
    Ok(())
}

/// Criterio de homologación: dimensiones sin NA en el mes actual (desde el día 1 hasta hoy).
/// Criterio de nulos, NA o vacíos: 8 dimensiones por servidor, mes actual.
async fn evaluar_nulls(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    let mut slugs: Vec<&str> = vec![dimension_de_servidor];
    slugs.extend(venta_autos::nulls_na_vacios::DIMENSIONES.iter().map(|(slug, _)| *slug));
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let filas = homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs, desde, hoy).await?;

    let veredicto = venta_autos::nulls_na_vacios::nulls_na_vacios(&filas, dms_de);
    println!("  Venta Autos › Nulls, NA o vacíos ({} filas, desde {}):", filas.len(), desde);
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            let fallas: Vec<&str> = servidor
                .items
                .iter()
                .filter(|item| !item.cumple)
                .map(|item| item.dimension.as_str())
                .collect();
            let detalle = if fallas.is_empty() { "cumple".to_string() } else { format!("falla en: {}", fallas.join(", ")) };
            println!("      - {}: {:.2} · {detalle}", servidor.servidor, servidor.calificacion);
        }
    }
    println!("  Calificación de nulls, NA o vacíos: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
    println!("  {}", veredicto.motivo);
    Ok(salida::criterio_de_nulls(&veredicto))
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
    let filas = venta_autos::informacion_negativa_positiva::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hoy,
    )
    .await?;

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
    Ok(salida::criterio_de_negativa_o_positiva(&veredicto))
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
    let filas = venta_autos::informacion_duplicada::datos::filas(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hoy,
    )
    .await?;

    let veredicto = venta_autos::informacion_duplicada::duplicados(&filas, dms_de);
    println!(
        "  Venta Autos › Información duplicada ({} filas, desde {}):",
        filas.len(),
        desde
    );
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            println!(
                "      - {}: {:.2} · {} de {} grupos duplicados",
                servidor.servidor,
                servidor.calificacion,
                servidor.duplicados.len(),
                servidor.grupos_evaluados
            );
        }
    }
    println!("  Calificación de duplicados: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
    println!("  {}", veredicto.motivo);
    Ok(salida::criterio_de_duplicados(&veredicto))
}

async fn evaluar_homologacion(
    http: &Client,
    token: &str,
    clave_del_cubo: i64,
    direccion_api: &str,
    hoy: NaiveDate,
    dimension_de_servidor: &str,
    dms_de: &BTreeMap<String, String>,
) -> Result<CriterioDelArchivo, String> {
    // Primero el servidor, luego las dimensiones de homologación.
    let mut slugs: Vec<&str> = vec![dimension_de_servidor];
    slugs.extend(homologacion::DIMENSIONES.iter().map(|(slug, _)| *slug));
    let desde = homologacion::datos::primer_dia_del_mes(hoy);
    let filas = homologacion::datos::filas(http, direccion_api, token, clave_del_cubo, &slugs, desde, hoy).await?;

    let veredicto = homologacion::homologacion(&filas, dms_de);
    println!("  Venta Autos › Homologación ({} filas, desde {}):", veredicto.filas_evaluadas, desde);
    for dms in &veredicto.dms {
        println!("    DMS {} · {:.2}", dms.dms, dms.calificacion);
        for servidor in &dms.servidores {
            let fallas: Vec<&str> = servidor
                .items
                .iter()
                .filter(|item| !item.cumple)
                .map(|item| item.dimension.as_str())
                .collect();
            let detalle = if fallas.is_empty() { "cumple".to_string() } else { format!("NA en: {}", fallas.join(", ")) };
            println!("      - {}: {:.2} · {detalle}", servidor.servidor, servidor.calificacion);
        }
    }
    println!("  Calificación de homologación: {:.2} / 10 (promedio de DMS)", veredicto.calificacion);
    println!("  {}", veredicto.motivo);
    Ok(salida::criterio_de_homologacion(&veredicto))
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

    match sesion.dms_de_los_servidores(http, &cuenta).await {
        Ok(mapa) => mapa,
        Err(error) => {
            println!("  Aviso: no se pudieron leer los DMS de los servidores: {error}");
            BTreeMap::new()
        }
    }
}
