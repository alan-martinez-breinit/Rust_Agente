mod artus;
mod auth;
mod backend;
mod cache;
mod calendario;
mod lectura;
mod red;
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

    artus::fijar_dimensiones_del_cubo(&esquema.dimensiones);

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
        .map(|(servidor, actividad)| {
            let dms = dms_de.get(&servidor).cloned().unwrap_or_else(|| "(sin DMS)".to_string());
            ServidorObservado {
                servidor,
                dias: actividad.dias,
                unidades: actividad.unidades,
                dms,
            }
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

    // Un solo archivo: cliente → cubo → criterios.
    // Criterio 3: información duplicada.
    let criterio_duplicados =
        evaluar_duplicados(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de).await?;
    // Criterio 5: nulls, NA o vacíos.
    // Criterios 2 y 5: homologación y nulos salen de una sola lectura.
    let (criterio_homologacion, criterio_nulls) =
        evaluar_homologacion_y_nulls(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de).await?;
    // Prefijos en las claves de Clientes (6.1 de la rúbrica): clientes del mes por servidor.
    let criterio_prefijos = evaluar_prefijos(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &cliente.identificador,
        &dms_de,
    )
    .await?;
    // Criterio 6: formato de datos.
    let criterio_formato = evaluar_formato(
        http,
        &token,
        esquema.clave,
        &cliente.direccion_api,
        hoy,
        &dimension,
        &dms_de,
        &esquema.nombres_de_dimensiones,
    )
    .await?;
    // Criterio 4: información negativa o positiva.
    let criterio_negativa =
        evaluar_negativa_o_positiva(http, &token, esquema.clave, &cliente.direccion_api, hoy, &dimension, &dms_de)
            .await?;
    let mut criterios = vec![
        criterio_informacion,
        criterio_homologacion,
        criterio_duplicados,
        criterio_negativa,
        criterio_nulls,
        criterio_formato,
        criterio_prefijos,
    ];
    // Los servidores del DMS que el agente conoce y que un criterio no trajo (sin registros en el mes) quedan sin nota.
    let mut universo: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (servidor, dms) in &dms_de {
        universo.entry(dms.clone()).or_default().push(servidor.clone());
    }
    let sin_registros = salida::completar_servidores_sin_registros(&mut criterios, &universo);
    if sin_registros > 0 {
        println!("  Sin registros en el mes: {sin_registros} servidor(es) quedan sin nota en sus criterios (no cuentan en los promedios).");
    }
    let cubo = salida::cubo("Venta Autos", hoy, fecha_esperada, criterios);
    let archivo = salida::ArchivoDelCliente {
        cliente: cliente.identificador.clone(),
        cubo,
    };
    println!(
        "  Peticiones de lectura en este cliente: {}",
        red::peticiones() - peticiones_al_inicio
    );
    let ruta = salida::guardar(&cliente.identificador, &archivo)?;
    println!("  JSON: {}", ruta.display());

    // El JSON ya quedó guardado: un fallo del backend no pierde la evaluación.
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
