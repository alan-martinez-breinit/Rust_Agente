//! Orquestación del Criterio 1 para un cliente y el cubo «Venta Autos».
//!
//! Une dos fuentes: Artus (frescura por `date_key`) y backend DCA (árbol
//! DMS → servidor/ERP → tarea → ejecuciones). La regla de calificación vive en
//! `calificacion`; las fechas, en `calendario`; la red, en `api_de_artus` y
//! `api_del_backend`.

use std::collections::BTreeMap;

use chrono::{Days, NaiveDate};
use reqwest::Client;

use super::api_de_artus::{
    CANDIDATOS_DE_SERVIDOR, DIMENSION_DEL_DIA, INDICADOR_DE_UNIDADES_VENDIDAS, ServidorObservado,
    combinar_observaciones, consultar_servidores_y_dias, esquema_del_cubo,
};
use super::api_del_backend::{
    CUBO_DE_VENTA_AUTOS, TareaDeEjecucion, consultar_ejecuciones_del_cubo,
    consultar_ubicacion_de_la_ejecucion,
};
use super::calendario::{dia_habil_anterior, formatear_date_key, formatear_dia, hoy_en_mexico};
use super::calificacion::{VeredictoDeServidor, calificar_servidores};
use super::resolucion_de_cuenta::resolver_cuenta_del_backend;
use super::resultado::{
    DmsEvaluado, EjecucionDeLaTarea, EvaluacionDeInformacionActualizada, ServidorEvaluado,
    TareaEvaluada, guardar,
};
use super::sesion_del_backend::SesionDelBackend;

/// Nombre con el que se busca el cubo en el esquema, para el aviso de omisión.
const NOMBRE_ESPERADO_DEL_CUBO: &str = "Venta Autos";
/// Días hacia atrás de la ventana de frescura en Artus.
const DIAS_HACIA_ATRAS_FRESCURA: u64 = 31;
/// Un día hacia adelante: algunos repositorios ya traen el día de hoy cargado.
const DIAS_HACIA_ADELANTE: u64 = 1;
/// Días hacia atrás para listar ejecuciones del backend (misma ventana que la frescura).
const DIAS_HACIA_ATRAS_EJECUCIONES: u64 = 31;

/// Evalúa el Criterio 1 del cliente y escribe el JSON.
///
/// La frescura sale de Artus; la estructura DMS/servidor/tarea/ejecuciones sale
/// del backend. Si no hay backend, se escribe igual la frescura de Artus sin árbol.
pub async fn evaluar_cliente(
    cliente_http: &Client,
    direccion_api: &str,
    token_de_acceso: &str,
    identificador_del_cliente: &str,
    repositorio: Option<&str>,
    sesion_del_backend: Option<&SesionDelBackend>,
) -> Result<(), String> {
    let hoy = hoy_en_mexico();
    let date_key_esperado = dia_habil_anterior(hoy);

    let esquema = esquema_del_cubo(cliente_http, direccion_api, token_de_acceso).await?;
    let (observados, lecturas, dimension_de_servidor, nombre_del_cubo, nota_artus) =
        if let Some(cubo) = esquema {
            let nombre = cubo.nombre.clone();
            let dimension = cubo.dimension_de_servidor().map(str::to_string);
            if let Some(dimension_real) = dimension.clone() {
                if !cubo.tiene_la_dimension_del_dia()
                    || !cubo.tiene_el_indicador_de_unidades_vendidas()
                {
                    (
                        Vec::new(),
                        0,
                        Some(dimension_real),
                        nombre,
                        Some(format!(
                            "No se pudo medir la frescura: al cubo le falta la dimensión «{DIMENSION_DEL_DIA}» o el indicador «{INDICADOR_DE_UNIDADES_VENDIDAS}»."
                        )),
                    )
                } else {
                    let (obs, lecturas) = observar_servidores(
                        cliente_http,
                        direccion_api,
                        token_de_acceso,
                        cubo.clave,
                        &dimension_real,
                        date_key_esperado - Days::new(DIAS_HACIA_ATRAS_FRESCURA),
                        hoy + Days::new(DIAS_HACIA_ADELANTE),
                        date_key_esperado,
                    )
                    .await?;
                    (obs, lecturas, Some(dimension_real), nombre, None)
                }
            } else {
                (
                    Vec::new(),
                    0,
                    None,
                    nombre.clone(),
                    Some(format!(
                        "El esquema del cubo «{nombre}» no trae ninguna dimensión llamada {}.",
                        CANDIDATOS_DE_SERVIDOR.join(", ")
                    )),
                )
            }
        } else {
            // Sin cubo en Artus: se omite la frescura pero igual se intenta el árbol del backend.
            (
                Vec::new(),
                0,
                None,
                NOMBRE_ESPERADO_DEL_CUBO.to_string(),
                Some(format!(
                    "El cliente no tiene el cubo «{NOMBRE_ESPERADO_DEL_CUBO}» en Artus; se omite la frescura."
                )),
            )
        };

    let (arbol_dms, cuenta_del_backend, nota_backend) =
        cargar_arbol_del_backend(cliente_http, identificador_del_cliente, sesion_del_backend, hoy)
            .await;

    let evaluacion = armar_evaluacion(
        identificador_del_cliente,
        direccion_api,
        repositorio,
        cuenta_del_backend.as_deref(),
        &nombre_del_cubo,
        dimension_de_servidor.as_deref(),
        &observados,
        arbol_dms,
        lecturas,
        hoy,
        combinar_notas(nota_artus, nota_backend),
    );

    escribir(identificador_del_cliente, evaluacion)
}

/// Registra el criterio cuando Artus no pudo iniciar sesión. El árbol DMS se
/// intenta igual desde el backend; la frescura queda sin calificar.
pub async fn registrar_error_de_artus(
    cliente_http: &Client,
    identificador_del_cliente: &str,
    direccion_api: &str,
    error_de_artus: &str,
    sesion_del_backend: Option<&SesionDelBackend>,
) -> Result<(), String> {
    let hoy = hoy_en_mexico();
    let (arbol_dms, cuenta_del_backend, nota_backend) =
        cargar_arbol_del_backend(cliente_http, identificador_del_cliente, sesion_del_backend, hoy)
            .await;

    let nota = combinar_notas(
        Some(format!(
            "Sin sesión de Artus no se pudo medir la frescura (date_key): {error_de_artus}"
        )),
        nota_backend,
    );

    let evaluacion = armar_evaluacion(
        identificador_del_cliente,
        direccion_api,
        None,
        cuenta_del_backend.as_deref(),
        NOMBRE_ESPERADO_DEL_CUBO,
        None,
        &[],
        arbol_dms,
        0,
        hoy,
        nota,
    );

    escribir(identificador_del_cliente, evaluacion)
}

fn combinar_notas(primera: Option<String>, segunda: Option<String>) -> Option<String> {
    match (primera, segunda) {
        (Some(a), Some(b)) => Some(format!("{a} | {b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// Consulta los servidores en Artus y, si la primera lectura deja el cubo en 0,
/// repite una vez y une los días de ambas (protección ante réplica atrasada).
async fn observar_servidores(
    cliente_http: &Client,
    direccion_api: &str,
    token_de_acceso: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
    date_key_esperado: NaiveDate,
) -> Result<(Vec<ServidorObservado>, u8), String> {
    let primera = consultar_servidores_y_dias(
        cliente_http,
        direccion_api,
        token_de_acceso,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;

    let (calificacion, _, _) = calificar_servidores(&primera, date_key_esperado);
    if calificacion == 10 {
        return Ok((primera, 1));
    }

    let confirmacion = consultar_servidores_y_dias(
        cliente_http,
        direccion_api,
        token_de_acceso,
        clave_del_cubo,
        dimension_de_servidor,
        desde,
        hasta,
    )
    .await?;

    Ok((combinar_observaciones(&primera, &confirmacion), 2))
}

/// Carga el árbol DMS → servidor/ERP → tarea → ejecuciones desde el backend.
/// Si no hay sesión o no se puede resolver la cuenta, devuelve árbol vacío y una nota.
async fn cargar_arbol_del_backend(
    cliente_http: &Client,
    identificador_del_cliente: &str,
    sesion_del_backend: Option<&SesionDelBackend>,
    hoy: NaiveDate,
) -> (Vec<DmsEvaluado>, Option<String>, Option<String>) {
    let Some(sesion) = sesion_del_backend else {
        return (
            Vec::new(),
            None,
            Some("No hay sesión del backend DCA; no se pudo construir el árbol DMS/servidores/tareas.".to_string()),
        );
    };

    let Some(cuenta) = resolver_cuenta_del_backend(identificador_del_cliente, &sesion.cuentas_del_backend) else {
        let nota = if sesion.cuentas_del_backend.is_empty() {
            "No se pudieron leer las cuentas del backend; no se pudo construir el árbol DMS/servidores/tareas.".to_string()
        } else {
            format!(
                "No se encontró la cuenta «{identificador_del_cliente}» en el backend (cuentas conocidas: {}).",
                sesion.cuentas_del_backend.join(", ")
            )
        };
        return (Vec::new(), None, Some(nota));
    };

    if let Some(cubos) = sesion.cubos_de_la_cuenta(&cuenta) {
        let tiene_cubo = cubos.iter().any(|cubo| cubo == CUBO_DE_VENTA_AUTOS);
        if !tiene_cubo {
            return (
                Vec::new(),
                Some(cuenta.clone()),
                Some(format!(
                    "La cuenta «{cuenta}» no tiene el cubo «{CUBO_DE_VENTA_AUTOS}» en el backend; no hay ejecuciones que listar."
                )),
            );
        }
    }

    let desde = formatear_dia(hoy - Days::new(DIAS_HACIA_ATRAS_EJECUCIONES));
    let hasta = formatear_dia(hoy + Days::new(DIAS_HACIA_ADELANTE));

    let ejecuciones = match consultar_ejecuciones_del_cubo(
        cliente_http,
        &sesion.autenticacion.direccion,
        &sesion.token_de_sesion,
        &cuenta,
        &desde,
        &hasta,
    )
    .await
    {
        Ok(ejecuciones) => ejecuciones,
        Err(error) => {
            return (
                Vec::new(),
                Some(cuenta),
                Some(format!("No se pudieron leer las ejecuciones del backend: {error}")),
            );
        }
    };

    let arbol = agrupar_ejecuciones_en_arbol(cliente_http, sesion, ejecuciones).await;
    (arbol, Some(cuenta), None)
}

struct TareaAgrupada {
    nombre: String,
    servidor: String,
    ejecuciones: Vec<TareaDeEjecucion>,
}

/// Agrupa las ejecuciones del backend en DMS → servidor/ERP → tarea → ejecuciones.
async fn agrupar_ejecuciones_en_arbol(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    ejecuciones: Vec<TareaDeEjecucion>,
) -> Vec<DmsEvaluado> {
    let mut tareas: BTreeMap<(String, String), TareaAgrupada> = BTreeMap::new();
    for ejecucion in ejecuciones {
        let nombre = ejecucion
            .nombre_de_la_tarea
            .clone()
            .unwrap_or_else(|| "(tarea sin nombre)".to_string());
        let servidor = ejecucion
            .servidor
            .clone()
            .unwrap_or_else(|| "(servidor sin nombre)".to_string());
        let clave = (servidor.clone(), nombre.clone());
        let entrada = tareas.entry(clave).or_insert_with(|| TareaAgrupada {
            nombre,
            servidor,
            ejecuciones: Vec::new(),
        });
        entrada.ejecuciones.push(ejecucion);
    }

    let mut grupos: BTreeMap<(String, String, String), Vec<TareaEvaluada>> = BTreeMap::new();
    for (_, mut tarea) in tareas {
        ordenar_ejecuciones(&mut tarea.ejecuciones);
        let (dms, erp) = resolver_ubicacion(
            cliente_http,
            sesion,
            &tarea.ejecuciones,
            &tarea.servidor,
            &tarea.nombre,
        )
        .await;
        let ejecuciones = tarea.ejecuciones.iter().map(convertir_ejecucion).collect();
        grupos
            .entry((dms, tarea.servidor, erp))
            .or_default()
            .push(TareaEvaluada {
                tarea: tarea.nombre,
                ejecuciones,
            });
    }

    let mut dms_map: BTreeMap<String, Vec<ServidorEvaluado>> = BTreeMap::new();
    for ((dms, servidor, erp), tareas) in grupos {
        dms_map.entry(dms).or_default().push(ServidorEvaluado {
            servidor,
            erp: Some(erp),
            date_key: None,
            calificacion: 0,
            motivo: "Sin veredicto de Artus para este servidor.".to_string(),
            tareas,
        });
    }

    dms_map
        .into_iter()
        .map(|(dms, servidores)| DmsEvaluado {
            dms,
            calificacion: 0,
            motivo: String::new(),
            servidores,
        })
        .collect()
}

fn texto_no_vacio(valor: Option<String>) -> Option<String> {
    valor.and_then(|texto| {
        let limpio = texto.trim().to_string();
        if limpio.is_empty() { None } else { Some(limpio) }
    })
}

async fn resolver_ubicacion(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    ejecuciones: &[TareaDeEjecucion],
    servidor: &str,
    nombre_tarea: &str,
) -> (String, String) {
    let mas_reciente = ejecuciones.iter().find(|e| e.identificador.is_some());
    if let Some(ejecucion) = mas_reciente {
        if let Some(id) = ejecucion.identificador.as_deref() {
            if let Ok(ubicacion) = consultar_ubicacion_de_la_ejecucion(
                cliente_http,
                &sesion.autenticacion.direccion,
                &sesion.token_de_sesion,
                id,
            )
            .await
            {
                let erp = texto_no_vacio(ubicacion.erp.clone());
                let dms = texto_no_vacio(ubicacion.dms)
                    .or_else(|| ejecuciones.iter().find_map(|e| texto_no_vacio(e.origen_dms.clone())))
                    .or_else(|| erp.as_deref().and_then(|nombre| sesion.catalogo_de_erp.dms_por_erp(nombre)))
                    .or_else(|| sesion.catalogo_de_erp.resolver_por_texto(nombre_tarea).map(|(dms, _)| dms))
                    .or_else(|| sesion.catalogo_de_erp.resolver_por_texto(servidor).map(|(dms, _)| dms))
                    .or_else(|| sesion.catalogo_de_erp.dms_por_texto(nombre_tarea))
                    .or_else(|| sesion.catalogo_de_erp.dms_por_texto(servidor));
                let erp_resuelto = erp
                    .or_else(|| sesion.catalogo_de_erp.resolver_por_texto(nombre_tarea).map(|(_, erp)| erp))
                    .unwrap_or_else(|| servidor.to_string());
                let dms_resuelto = dms.unwrap_or_else(|| "(sin DMS)".to_string());
                return (dms_resuelto, erp_resuelto);
            }
        }
    }

    // Sin detalle de ejecución: usar source_system, luego catálogo ERP por tarea/servidor.
    let dms_directo = ejecuciones.iter().find_map(|e| texto_no_vacio(e.origen_dms.clone()));
    let por_tarea = sesion.catalogo_de_erp.resolver_por_texto(nombre_tarea);
    let por_servidor = sesion.catalogo_de_erp.resolver_por_texto(servidor);
    let dms_por_nombre = sesion.catalogo_de_erp.dms_por_texto(nombre_tarea)
        .or_else(|| sesion.catalogo_de_erp.dms_por_texto(servidor));
    let (dms, erp) = match (dms_directo, por_tarea, por_servidor, dms_por_nombre) {
        (Some(dms), Some((_, erp)), _, _) => (dms, erp),
        (Some(dms), None, Some((_, erp)), _) => (dms, erp),
        (Some(dms), None, None, _) => (dms, servidor.to_string()),
        (None, Some((dms, erp)), _, _) => (dms, erp),
        (None, None, Some((dms, erp)), _) => (dms, erp),
        (None, None, None, Some(dms)) => (dms, servidor.to_string()),
        (None, None, None, None) => ("(sin DMS)".to_string(), servidor.to_string()),
    };
    (dms, erp)
}

fn ordenar_ejecuciones(ejecuciones: &mut [TareaDeEjecucion]) {
    ejecuciones.sort_by(|a, b| {
        momento_de_orden(b)
            .cmp(&momento_de_orden(a))
            .then_with(|| b.identificador.cmp(&a.identificador))
    });
}

fn momento_de_orden(tarea: &TareaDeEjecucion) -> Option<chrono::NaiveDateTime> {
    tarea
        .ultima_actividad
        .as_deref()
        .and_then(super::calendario::leer_date_key_hora)
        .or_else(|| {
            tarea
                .inicio_de_la_actividad
                .as_deref()
                .and_then(super::calendario::leer_date_key_hora)
        })
}

fn convertir_ejecucion(ejecucion: &TareaDeEjecucion) -> EjecucionDeLaTarea {
    EjecucionDeLaTarea {
        inicio: ejecucion.inicio_de_la_actividad.clone(),
        fin: ejecucion.ultima_actividad.clone(),
        estatus: ejecucion.estatus_de_terminacion.clone(),
        carga_hasta: ejecucion.fin_del_rango_de_carga.clone(),
        registros_insertados: ejecucion.registros_insertados,
    }
}

/// Normaliza nombre para empatar servidor de Artus con servidor del backend.
fn normalizar_nombre(texto: &str) -> String {
    texto
        .chars()
        .filter_map(|caracter| match caracter {
            'a'..='z' | 'A'..='Z' | '0'..='9' => Some(caracter.to_ascii_uppercase()),
            'á' | 'Á' => Some('A'),
            'é' | 'É' => Some('E'),
            'í' | 'Í' => Some('I'),
            'ó' | 'Ó' => Some('O'),
            'ú' | 'Ú' | 'ü' | 'Ü' => Some('U'),
            'ñ' | 'Ñ' => Some('N'),
            _ => None,
        })
        .collect()
}

/// Aplica el veredicto de frescura de Artus sobre los servidores del árbol del backend.
/// Los servidores que Artus reporta pero que no existen en el backend se agregan
/// bajo un DMS "(sin DMS en backend)" para no perderlos.
fn aplicar_veredictos_de_artus(
    arbol_dms: &mut Vec<DmsEvaluado>,
    veredictos: Vec<VeredictoDeServidor>,
) {
    let mut pendientes: BTreeMap<String, VeredictoDeServidor> = BTreeMap::new();
    for veredicto in veredictos {
        pendientes.insert(normalizar_nombre(&veredicto.servidor), veredicto);
    }

    for dms in arbol_dms.iter_mut() {
        for servidor in dms.servidores.iter_mut() {
            let clave = normalizar_nombre(&servidor.servidor);
            if let Some(veredicto) = pendientes.remove(&clave) {
                servidor.date_key = veredicto.date_key;
                servidor.calificacion = veredicto.calificacion;
                servidor.motivo = veredicto.motivo;
            }
        }
    }

    if !pendientes.is_empty() {
        let mut servidores_huerfanos: Vec<ServidorEvaluado> = pendientes
            .into_values()
            .map(|veredicto| ServidorEvaluado {
                servidor: veredicto.servidor,
                erp: None,
                date_key: veredicto.date_key,
                calificacion: veredicto.calificacion,
                motivo: veredicto.motivo,
                tareas: Vec::new(),
            })
            .collect();
        servidores_huerfanos.sort_by(|a, b| a.servidor.cmp(&b.servidor));
        arbol_dms.push(DmsEvaluado {
            dms: "(sin DMS en backend)".to_string(),
            calificacion: 0,
            motivo: String::new(),
            servidores: servidores_huerfanos,
        });
    }
}

fn recalcular_calificaciones(arbol_dms: &mut [DmsEvaluado]) {
    for dms in arbol_dms.iter_mut() {
        // Solo califican los servidores con veredicto de Artus (tienen date_key).
        // Los que solo existen en backend se muestran, pero no penalizan.
        let evaluados: Vec<&ServidorEvaluado> = dms
            .servidores
            .iter()
            .filter(|servidor| servidor.date_key.is_some())
            .collect();
        let total = evaluados.len();
        let al_dia = evaluados
            .iter()
            .filter(|servidor| servidor.calificacion == 10)
            .count();
        let atrasados = total.saturating_sub(al_dia);
        let sin_veredicto = dms
            .servidores
            .iter()
            .filter(|servidor| servidor.date_key.is_none())
            .count();

        dms.calificacion = if total > 0 && atrasados == 0 { 10 } else { 0 };
        dms.motivo = if total == 0 {
            if sin_veredicto > 0 {
                format!("{sin_veredicto} servidores sin veredicto de Artus (solo backend).")
            } else {
                "Sin servidores.".to_string()
            }
        } else if atrasados == 0 {
            if sin_veredicto > 0 {
                format!("Los {total} servidores evaluados por Artus están al día ({sin_veredicto} sin veredicto de Artus).")
            } else {
                format!("Todos los {total} servidores del DMS están al día.")
            }
        } else {
            format!("{atrasados} de {total} servidores evaluados por Artus no están al día.")
        };
    }
}

/// Arma el resultado completo.
fn armar_evaluacion(
    identificador_del_cliente: &str,
    direccion_api: &str,
    repositorio: Option<&str>,
    cuenta_del_backend: Option<&str>,
    nombre_del_cubo: &str,
    dimension_de_servidor: Option<&str>,
    observados: &[ServidorObservado],
    mut arbol_dms: Vec<DmsEvaluado>,
    lecturas: u8,
    hoy: NaiveDate,
    nota: Option<String>,
) -> EvaluacionDeInformacionActualizada {
    let date_key_esperado = dia_habil_anterior(hoy);
    let (calificacion, motivo, veredictos) = calificar_servidores(observados, date_key_esperado);

    let servidores_al_dia = veredictos
        .iter()
        .filter(|veredicto| veredicto.calificacion == 10)
        .count();
    let servidores_atrasados = veredictos.len().saturating_sub(servidores_al_dia);

    aplicar_veredictos_de_artus(&mut arbol_dms, veredictos);
    recalcular_calificaciones(&mut arbol_dms);

    // Los contadores del criterio son los de Artus (fuente de la frescura).
    // Los servidores que solo existen en backend (sin veredicto Artus) quedan en
    // el árbol con su motivo, pero no se cuentan como "atrasados por date_key".
    EvaluacionDeInformacionActualizada {
        cliente: identificador_del_cliente.to_string(),
        cubo: nombre_del_cubo.to_string(),
        direccion_api: direccion_api.to_string(),
        repositorio: repositorio.map(str::to_string),
        cuenta_del_backend: cuenta_del_backend.map(str::to_string),
        dimension_de_servidor: dimension_de_servidor.map(str::to_string),
        dia_evaluado: formatear_dia(hoy),
        date_key_esperado: Some(formatear_date_key(date_key_esperado)),
        calificacion_del_cubo: calificacion,
        servidores_al_dia,
        servidores_atrasados,
        lecturas_de_la_consulta: lecturas,
        resultado_del_flujo: motivo,
        dms: arbol_dms,
        nota,
    }
}

fn escribir(
    identificador_del_cliente: &str,
    evaluacion: EvaluacionDeInformacionActualizada,
) -> Result<(), String> {
    let ruta = guardar(identificador_del_cliente, &evaluacion)?;
    let total_servidores: usize = evaluacion
        .dms
        .iter()
        .map(|dms| dms.servidores.len())
        .sum();

    println!(
        "  Información actualizada: {} pts · {} DMS · {} servidores ({} al día, {} atrasados) · {} lectura(s) · date_key esperado {} · {}",
        evaluacion.calificacion_del_cubo,
        evaluacion.dms.len(),
        total_servidores,
        evaluacion.servidores_al_dia,
        evaluacion.servidores_atrasados,
        evaluacion.lecturas_de_la_consulta,
        evaluacion
            .date_key_esperado
            .as_deref()
            .unwrap_or("sin definir"),
        ruta.display()
    );

    Ok(())
}


#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha valida")
    }

    fn observado(nombre: &str, dias: &[&str]) -> ServidorObservado {
        ServidorObservado { servidor: nombre.to_string(), dias: dias.iter().map(|d| d.to_string()).collect() }
    }

    fn tarea(nombre: &str) -> TareaEvaluada {
        TareaEvaluada { tarea: nombre.to_string(), ejecuciones: vec![EjecucionDeLaTarea { inicio: Some("2026-12-08 04:00:00".to_string()), fin: None, estatus: "success".to_string(), carga_hasta: Some("2026-12-08 00:00:00".to_string()), registros_insertados: Some(1) }] }
    }

    fn arbol_base() -> Vec<DmsEvaluado> {
        vec![DmsEvaluado {
            dms: "BPRO".to_string(),
            calificacion: 0,
            motivo: String::new(),
            servidores: vec![
                ServidorEvaluado { servidor: "CABSA".to_string(), erp: Some("ERP CABSA".to_string()), date_key: None, calificacion: 0, motivo: "sin".to_string(), tareas: vec![tarea("t1")] },
                ServidorEvaluado { servidor: "DELRIO MATRIZ".to_string(), erp: Some("ERP DELRIO".to_string()), date_key: None, calificacion: 0, motivo: "sin".to_string(), tareas: vec![tarea("t2")] },
            ],
        }]
    }

    #[test]
    fn pega_el_veredicto_de_artus_al_servidor_del_backend() {
        let mut arbol = arbol_base();
        let veredictos = vec![
            VeredictoDeServidor { servidor: "CABSA".to_string(), date_key: Some("2026/12/07".to_string()), calificacion: 10, motivo: "ok".to_string(), dias: vec!["2026/12/07".to_string()] },
            VeredictoDeServidor { servidor: "DELRIO MATRIZ".to_string(), date_key: Some("2026/12/07".to_string()), calificacion: 10, motivo: "ok".to_string(), dias: vec!["2026/12/07".to_string()] },
        ];
        aplicar_veredictos_de_artus(&mut arbol, veredictos);
        recalcular_calificaciones(&mut arbol);
        assert_eq!(arbol.len(), 1);
        assert_eq!(arbol[0].calificacion, 10);
        assert_eq!(arbol[0].servidores[0].date_key.as_deref(), Some("2026/12/07"));
        assert_eq!(arbol[0].servidores[0].calificacion, 10);
        assert_eq!(arbol[0].servidores[1].erp.as_deref(), Some("ERP DELRIO"));
    }

    #[test]
    fn servidor_de_artus_sin_backend_se_agrega_como_huerfano() {
        let mut arbol = arbol_base();
        let veredictos = vec![
            VeredictoDeServidor { servidor: "CABSA".to_string(), date_key: Some("2026/12/07".to_string()), calificacion: 10, motivo: "ok".to_string(), dias: vec![] },
            VeredictoDeServidor { servidor: "OTRO".to_string(), date_key: Some("2026/12/05".to_string()), calificacion: 0, motivo: "atrasado".to_string(), dias: vec![] },
        ];
        aplicar_veredictos_de_artus(&mut arbol, veredictos);
        recalcular_calificaciones(&mut arbol);
        assert_eq!(arbol.len(), 2);
        assert_eq!(arbol[1].dms, "(sin DMS en backend)");
        assert_eq!(arbol[1].servidores[0].servidor, "OTRO");
        assert_eq!(arbol[1].servidores[0].calificacion, 0);
    }

    #[test]
    fn armar_evaluacion_calcula_todo_o_nada_y_conserva_arbol() {
        let arbol = arbol_base();
        let observados = vec![observado("CABSA", &["2026/12/07"]), observado("DELRIO MATRIZ", &["2026/12/07"])];
        let evaluacion = armar_evaluacion(
            "CHEVRIO",
            "https://x/api/v1",
            Some("repo"),
            Some("Chev del Rio"),
            "Venta Autos",
            Some("servidor"),
            &observados,
            arbol,
            1,
            dia(2026, 12, 8),
            None,
        );
        assert_eq!(evaluacion.calificacion_del_cubo, 10);
        assert_eq!(evaluacion.servidores_al_dia, 2);
        assert_eq!(evaluacion.dms.len(), 1);
        assert_eq!(evaluacion.dms[0].servidores[0].tareas[0].tarea, "t1");
        assert_eq!(evaluacion.dms[0].servidores[1].date_key.as_deref(), Some("2026/12/07"));
        assert_eq!(evaluacion.cuenta_del_backend.as_deref(), Some("Chev del Rio"));
    }

    #[test]
    fn armar_evaluacion_con_uno_atrasado_da_cero() {
        let arbol = arbol_base();
        let observados = vec![observado("CABSA", &["2026/12/07"]), observado("DELRIO MATRIZ", &["2026/11/30"])];
        let evaluacion = armar_evaluacion("CHEVRIO", "https://x/api/v1", None, Some("Chev del Rio"), "Venta Autos", Some("servidor"), &observados, arbol, 2, dia(2026, 12, 8), None);
        assert_eq!(evaluacion.calificacion_del_cubo, 0);
        assert_eq!(evaluacion.servidores_atrasados, 1);
        assert_eq!(evaluacion.dms[0].servidores[1].calificacion, 0);
        assert_eq!(evaluacion.lecturas_de_la_consulta, 2);
    }
}
