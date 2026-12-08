//! Orquestación del Criterio 1 para un cliente y el cubo «Venta Autos».
//!
//! Única responsabilidad: unir las piezas (sesión, resolución de cuenta,
//! llamadas al backend, calendario y calificación) y armar el árbol
//! cliente → DMS → ERP → tarea → ejecuciones. La regla vive en `calificacion`;
//! las fechas, en `calendario`.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Days, NaiveDate};
use reqwest::Client;

use super::api_del_backend::{
    CUBO_DE_VENTA_AUTOS, TareaDeEjecucion, consultar_ejecuciones_del_cubo,
    consultar_ubicacion_de_la_ejecucion,
};
use super::calendario::{
    calcular_dia_habil_anterior, formatear_dia, formatear_fin_del_dia, formatear_inicio_del_dia,
    formatear_momento, hora_de_corte, hoy_en_mexico,
};
use super::calificacion::{calificar_ultima_ejecucion, esta_terminada, momento_de_terminacion};
use super::resolucion_de_cuenta::resolver_cuenta_del_backend;
use super::resultado::{
    DmsEvaluado, EjecucionDeLaTarea, ErpEvaluado, EvaluacionDeInformacionActualizada,
    TareaEvaluada, guardar,
};
use super::sesion_del_backend::SesionDelBackend;
use crate::clientes::InformacionCubo;

/// Nombre interno del cubo en el catálogo de Artus (para saber si el cliente lo tiene).
const CUBO_DE_VENTA_AUTOS_EN_ARTUS: &str = "VentaAutos";
/// Días hacia atrás y hacia adelante que abarca la ventana de ejecuciones.
const DIAS_HACIA_ATRAS: u64 = 3;
const DIAS_HACIA_ADELANTE: u64 = 1;
/// Nombres de reemplazo cuando el backend no informa el DMS o el ERP.
const DMS_DESCONOCIDO: &str = "(sin DMS)";
const ERP_DESCONOCIDO: &str = "(sin ERP)";

/// Evalúa el Criterio 1 del cliente indicado y escribe el resultado en
/// `evaluacion/venta autos/informacion actualizada/<IDENTIFICADOR>.json`.
/// Si el catálogo de Artus llegó y no trae el cubo «Venta Autos», no hace nada.
pub async fn evaluar_cliente(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    identificador_del_cliente: &str,
    cubos: &[InformacionCubo],
) -> Result<(), String> {
    // Si el catálogo de Artus llegó, se respeta: sin el cubo «Venta Autos» no
    // hay nada que evaluar. Si el inicio de sesión de Artus falló (catálogo
    // vacío), el Criterio 1 se evalúa igual: solo depende del backend.
    let el_cliente_tiene_el_cubo = cubos.is_empty()
        || cubos
            .iter()
            .any(|cubo| cubo.nombre == CUBO_DE_VENTA_AUTOS_EN_ARTUS);
    if !el_cliente_tiene_el_cubo {
        return Ok(());
    }

    if sesion.cuentas_del_backend.is_empty() {
        return Err(
            "No hay cuentas del backend disponibles; no se puede ubicar el cliente.".to_string(),
        );
    }

    let evaluacion = construir_evaluacion(cliente_http, sesion, identificador_del_cliente).await?;
    let ruta = guardar(identificador_del_cliente, &evaluacion)?;

    println!(
        "  Información actualizada: {} pts · {} DMS · día hábil anterior: {} · {}",
        evaluacion.calificacion_del_cubo,
        evaluacion.dms.len(),
        evaluacion
            .dia_habil_anterior
            .clone()
            .unwrap_or_else(|| "sin definir".to_string()),
        ruta.display()
    );

    Ok(())
}

/// Una tarea ya agrupada, con sus ejecuciones de la más reciente a la más vieja.
struct TareaAgrupada<'a> {
    nombre: String,
    dms: String,
    erp: String,
    ejecuciones: Vec<&'a TareaDeEjecucion>,
}

/// Arma el resultado del Criterio 1: resuelve la cuenta, lee la ventana de
/// ejecuciones del cubo y califica cada nivel del árbol con la última ejecución
/// terminada antes de las 8:00 a.m.
async fn construir_evaluacion(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    identificador_del_cliente: &str,
) -> Result<EvaluacionDeInformacionActualizada, String> {
    let hoy = hoy_en_mexico();
    let corte = hora_de_corte(hoy);

    let dia_evaluado = formatear_dia(hoy);
    let hora_de_corte = formatear_momento(corte);

    let cuenta_del_backend =
        resolver_cuenta_del_backend(identificador_del_cliente, &sesion.cuentas_del_backend);

    let Some(cuenta) = cuenta_del_backend else {
        return Ok(EvaluacionDeInformacionActualizada {
            cliente: identificador_del_cliente.to_string(),
            cubo: CUBO_DE_VENTA_AUTOS.to_string(),
            cuenta_del_backend: None,
            dia_evaluado,
            hora_de_corte,
            dia_habil_anterior: None,
            calificacion_del_cubo: 0,
            resultado_del_flujo: "Sin cuenta en el backend".to_string(),
            dms: Vec::new(),
            nota: Some(format!(
                "No se encontró en el backend una cuenta que corresponda a «{identificador_del_cliente}»."
            )),
        });
    };

    if let Some(cubos) = sesion.cubos_de_la_cuenta(&cuenta) {
        if !cubos.iter().any(|cubo| cubo == CUBO_DE_VENTA_AUTOS) {
            return Ok(EvaluacionDeInformacionActualizada {
                cliente: identificador_del_cliente.to_string(),
                cubo: CUBO_DE_VENTA_AUTOS.to_string(),
                cuenta_del_backend: Some(cuenta.clone()),
                dia_evaluado,
                hora_de_corte,
                dia_habil_anterior: None,
                calificacion_del_cubo: 0,
                resultado_del_flujo: "Cubo no disponible en el backend".to_string(),
                dms: Vec::new(),
                nota: Some(format!(
                    "La cuenta «{cuenta}» no carga el cubo «{CUBO_DE_VENTA_AUTOS}» en el backend."
                )),
            });
        }
    }

    let desde = hoy - Days::new(DIAS_HACIA_ATRAS);
    let hasta = hoy + Days::new(DIAS_HACIA_ADELANTE);
    let ejecuciones = consultar_ejecuciones_del_cubo(
        cliente_http,
        &sesion.autenticacion.direccion,
        &sesion.token_de_sesion,
        &cuenta,
        &formatear_inicio_del_dia(desde),
        &formatear_fin_del_dia(hasta),
    )
    .await?;

    let dias_con_actividad: BTreeSet<NaiveDate> = ejecuciones
        .iter()
        .filter_map(|tarea| momento_de_terminacion(tarea).map(|momento| momento.date()))
        .collect();
    let dia_habil_anterior = calcular_dia_habil_anterior(hoy, &dias_con_actividad);

    let terminadas: Vec<&TareaDeEjecucion> = ejecuciones
        .iter()
        .filter(|tarea| esta_terminada(tarea))
        .filter(|tarea| momento_de_terminacion(tarea).is_none_or(|momento| momento < corte))
        .collect();

    // La última ejecución del cubo, de cualquiera de sus tareas.
    let ultima_del_cubo = terminadas
        .iter()
        .max_by_key(|tarea| momento_de_terminacion(tarea));
    let (calificacion_del_cubo, motivo_del_cubo) =
        calificar_ultima_ejecucion(ultima_del_cubo.copied(), Some(dia_habil_anterior));

    let tareas = agrupar_por_tarea(&terminadas);
    let tareas = resolver_dms_erp(cliente_http, sesion, tareas).await;
    let (dms_evaluados, tareas_sin_erp) =
        armar_arbol(&tareas, dia_habil_anterior);

    let mut avisos = Vec::new();
    if tareas_sin_erp > 0 {
        avisos.push(format!(
            "{tareas_sin_erp} tarea(s) sin ERP resuelto: el backend no lo informó para su ejecución más reciente."
        ));
    }

    Ok(EvaluacionDeInformacionActualizada {
        cliente: identificador_del_cliente.to_string(),
        cubo: CUBO_DE_VENTA_AUTOS.to_string(),
        cuenta_del_backend: Some(cuenta),
        dia_evaluado,
        hora_de_corte,
        dia_habil_anterior: Some(formatear_dia(dia_habil_anterior)),
        calificacion_del_cubo,
        resultado_del_flujo: motivo_del_cubo,
        dms: dms_evaluados,
        nota: if avisos.is_empty() {
            None
        } else {
            Some(avisos.join(" "))
        },
    })
}

/// Agrupa las ejecuciones por tarea, cada tarea con sus ejecuciones de la más
/// reciente a la más vieja.
fn agrupar_por_tarea<'a>(
    terminadas: &[&'a TareaDeEjecucion],
) -> Vec<(String, Vec<&'a TareaDeEjecucion>)> {
    let mut por_tarea: BTreeMap<String, Vec<&TareaDeEjecucion>> = BTreeMap::new();
    for tarea in terminadas {
        let nombre = tarea
            .nombre_de_la_tarea
            .clone()
            .unwrap_or_else(|| "(sin nombre de tarea)".to_string());
        por_tarea.entry(nombre).or_default().push(tarea);
    }

    por_tarea
        .into_iter()
        .map(|(nombre, mut ejecuciones)| {
            ejecuciones.sort_by(|izquierda, derecha| {
                momento_de_terminacion(derecha).cmp(&momento_de_terminacion(izquierda))
            });
            (nombre, ejecuciones)
        })
        .collect()
}

/// Completa cada tarea con su DMS (llave foránea `id_dms` de `ejecuciones`) y su
/// ERP, que solo se conocen pidiendo la fila completa de la ejecución más
/// reciente: el listado del monitor no los trae.
async fn resolver_dms_erp<'a>(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    tareas: Vec<(String, Vec<&'a TareaDeEjecucion>)>,
) -> Vec<TareaAgrupada<'a>> {
    let mut agrupadas = Vec::with_capacity(tareas.len());

    for (nombre, ejecuciones) in tareas {
        // `agrupar_por_tarea` garantiza al menos una ejecución.
        let Some(calificada) = ejecuciones.first().copied() else {
            continue;
        };

        let ubicacion = resolver_ubicacion(cliente_http, sesion, calificada).await;

        // El DMS de la fila (vía `id_dms`) manda; `source_system` del monitor
        // es el mismo valor y sirve de respaldo si la fila no lo trae.
        let dms = ubicacion
            .dms
            .or_else(|| {
                calificada
                    .origen_dms
                    .as_deref()
                    .map(str::trim)
                    .filter(|dms| !dms.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| DMS_DESCONOCIDO.to_string());

        let erp = ubicacion
            .erp
            .unwrap_or_else(|| ERP_DESCONOCIDO.to_string());

        agrupadas.push(TareaAgrupada {
            nombre,
            dms,
            erp,
            ejecuciones,
        });
    }

    agrupadas
}

/// Pregunta el DMS y el ERP de la ejecución indicada. Si no se puede resolver,
/// no se aborta la evaluación: se agrupa bajo los nombres de reemplazo y se
/// avisa en la nota.
async fn resolver_ubicacion(
    cliente_http: &Client,
    sesion: &SesionDelBackend,
    ejecucion: &TareaDeEjecucion,
) -> super::api_del_backend::UbicacionDeLaEjecucion {
    let Some(identificador) = ejecucion.identificador.as_deref() else {
        return Default::default();
    };

    match consultar_ubicacion_de_la_ejecucion(
        cliente_http,
        &sesion.autenticacion.direccion,
        &sesion.token_de_sesion,
        identificador,
    )
    .await
    {
        Ok(ubicacion) => ubicacion,
        Err(error) => {
            eprintln!("  Aviso: DMS y ERP de la ejecución {identificador}: {error}");
            Default::default()
        }
    }
}

/// Arma el árbol DMS → ERP → tareas y califica cada nivel con su última
/// ejecución. Devuelve también cuántas tareas quedaron sin ERP.
fn armar_arbol(
    tareas: &[TareaAgrupada<'_>],
    dia_habil_anterior: NaiveDate,
) -> (Vec<DmsEvaluado>, usize) {
    let mut por_dms: BTreeMap<&str, BTreeMap<&str, Vec<&TareaAgrupada<'_>>>> = BTreeMap::new();
    for tarea in tareas {
        por_dms
            .entry(tarea.dms.as_str())
            .or_default()
            .entry(tarea.erp.as_str())
            .or_default()
            .push(tarea);
    }

    let tareas_sin_erp = tareas
        .iter()
        .filter(|tarea| tarea.erp == ERP_DESCONOCIDO)
        .count();

    let mut dms_evaluados = Vec::with_capacity(por_dms.len());
    for (nombre_dms, erps) in por_dms {
        let mut erps_evaluados = Vec::with_capacity(erps.len());
        let mut ultima_del_dms: Option<&TareaDeEjecucion> = None;

        for (nombre_erp, tareas_del_erp) in erps {
            let mut tareas_evaluadas = Vec::with_capacity(tareas_del_erp.len());
            let mut ultima_del_erp: Option<&TareaDeEjecucion> = None;

            for tarea in tareas_del_erp {
                let Some(calificada) = tarea.ejecuciones.first().copied() else {
                    continue;
                };
                ultima_del_erp = mas_reciente(ultima_del_erp, Some(calificada));

                let (calificacion, motivo) =
                    calificar_ultima_ejecucion(Some(calificada), Some(dia_habil_anterior));

                tareas_evaluadas.push(TareaEvaluada {
                    tarea: tarea.nombre.clone(),
                    servidor: calificada.servidor.clone(),
                    calificacion,
                    motivo,
                    ejecuciones: tarea
                        .ejecuciones
                        .iter()
                        .enumerate()
                        .map(|(posicion, ejecucion)| EjecucionDeLaTarea {
                            inicio: ejecucion.inicio_de_la_actividad.clone(),
                            fin: ejecucion.ultima_actividad.clone(),
                            estatus: ejecucion.estatus_de_terminacion.clone(),
                            carga_hasta: ejecucion.fin_del_rango_de_carga.clone(),
                            registros_insertados: ejecucion.registros_insertados,
                            calificada: posicion == 0,
                        })
                        .collect(),
                });
            }

            ultima_del_dms = mas_reciente(ultima_del_dms, ultima_del_erp);
            let (calificacion, motivo) =
                calificar_ultima_ejecucion(ultima_del_erp, Some(dia_habil_anterior));

            erps_evaluados.push(ErpEvaluado {
                erp: nombre_erp.to_string(),
                calificacion,
                motivo,
                tareas: tareas_evaluadas,
            });
        }

        let (calificacion, motivo) =
            calificar_ultima_ejecucion(ultima_del_dms, Some(dia_habil_anterior));

        dms_evaluados.push(DmsEvaluado {
            dms: nombre_dms.to_string(),
            calificacion,
            motivo,
            erps: erps_evaluados,
        });
    }

    (dms_evaluados, tareas_sin_erp)
}

/// De dos ejecuciones, la terminada más tarde.
fn mas_reciente<'a>(
    actual: Option<&'a TareaDeEjecucion>,
    candidata: Option<&'a TareaDeEjecucion>,
) -> Option<&'a TareaDeEjecucion> {
    match (actual, candidata) {
        (None, otra) => otra,
        (algo, None) => algo,
        (Some(actual), Some(candidata)) => {
            if momento_de_terminacion(candidata) > momento_de_terminacion(actual) {
                Some(candidata)
            } else {
                Some(actual)
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use chrono::NaiveDate;

    fn ejecucion(nombre: &str, dms: &str, estatus: &str, carga: &str, inicio: &str) -> TareaDeEjecucion {
        TareaDeEjecucion {
            identificador: Some("1".to_string()),
            nombre_de_la_tarea: Some(nombre.to_string()),
            servidor: Some("Servidor".to_string()),
            origen_dms: Some(dms.to_string()),
            estatus_de_terminacion: estatus.to_string(),
            esta_en_curso: false,
            registros_insertados: Some(5),
            inicio_de_la_actividad: Some(inicio.to_string()),
            ultima_actividad: None,
            fin_del_rango_de_carga: Some(carga.to_string()),
        }
    }

    fn tarea<'a>(
        nombre: &str,
        dms: &str,
        erp: &str,
        ejecuciones: Vec<&'a TareaDeEjecucion>,
    ) -> TareaAgrupada<'a> {
        TareaAgrupada {
            nombre: nombre.to_string(),
            dms: dms.to_string(),
            erp: erp.to_string(),
            ejecuciones,
        }
    }

    fn dia_habil() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 6).expect("fecha válida")
    }

    #[test]
    fn anida_dms_erp_tarea_y_marca_solo_la_calificada() {
        let vieja = ejecucion("T1", "TXT", "success", "2026-12-05 00:00:00", "2026-12-06 02:00:00");
        let nueva = ejecucion("T1", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 02:00:00");
        let tareas = vec![tarea("T1", "TXT", "DCA TXT", vec![&nueva, &vieja])];

        let (dms, sin_erp) = armar_arbol(&tareas, dia_habil());

        assert_eq!(sin_erp, 0);
        assert_eq!(dms.len(), 1);
        assert_eq!(dms[0].dms, "TXT");
        assert_eq!(dms[0].erps.len(), 1);
        assert_eq!(dms[0].erps[0].erp, "DCA TXT");
        let ejecuciones = &dms[0].erps[0].tareas[0].ejecuciones;
        assert_eq!(ejecuciones.len(), 2);
        assert!(ejecuciones[0].calificada);
        assert!(!ejecuciones[1].calificada);
    }

    #[test]
    fn separa_dos_erp_del_mismo_dms() {
        let a = ejecucion("T1", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 02:00:00");
        let b = ejecucion("T2", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 03:00:00");
        let tareas = vec![
            tarea("T1", "TXT", "DCA TXT", vec![&a]),
            tarea("T2", "TXT", "DCA SIA", vec![&b]),
        ];

        let (dms, _) = armar_arbol(&tareas, dia_habil());

        assert_eq!(dms.len(), 1);
        assert_eq!(dms[0].erps.len(), 2);
        assert_eq!(dms[0].erps[0].erp, "DCA SIA");
        assert_eq!(dms[0].erps[1].erp, "DCA TXT");
    }

    #[test]
    fn el_dms_hereda_la_calificacion_de_su_ultima_ejecucion() {
        let al_dia = ejecucion("T1", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 02:00:00");
        let atrasada = ejecucion("T2", "TXT", "success", "2026-11-30 00:00:00", "2026-12-07 01:00:00");
        let tareas = vec![
            tarea("T1", "TXT", "DCA TXT", vec![&al_dia]),
            tarea("T2", "TXT", "DCA TXT", vec![&atrasada]),
        ];

        let (dms, _) = armar_arbol(&tareas, dia_habil());

        // La última ejecución del DMS es la de T1 (03:00 > 02:00) y sí quedó al día.
        assert_eq!(dms[0].calificacion, 10);
        assert_eq!(dms[0].erps[0].tareas[1].calificacion, 0);
    }

    #[test]
    fn cuenta_las_tareas_sin_erp() {
        let t = ejecucion("T1", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 02:00:00");
        let tareas = vec![tarea("T1", "TXT", ERP_DESCONOCIDO, vec![&t])];

        let (dms, sin_erp) = armar_arbol(&tareas, dia_habil());

        assert_eq!(sin_erp, 1);
        assert_eq!(dms[0].erps[0].erp, ERP_DESCONOCIDO);
    }

    #[test]
    fn ordena_las_ejecuciones_de_la_mas_reciente_a_la_mas_vieja() {
        let t1 = ejecucion("T1", "TXT", "fail", "2026-12-04 00:00:00", "2026-12-05 02:00:00");
        let t2 = ejecucion("T1", "TXT", "success", "2026-12-06 00:00:00", "2026-12-07 02:00:00");
        let t3 = ejecucion("T1", "TXT", "success", "2026-12-05 00:00:00", "2026-12-06 02:00:00");
        let terminadas = vec![&t1, &t2, &t3];

        let agrupadas = agrupar_por_tarea(&terminadas);

        let inicios: Vec<&str> = agrupadas[0]
            .1
            .iter()
            .map(|e| e.inicio_de_la_actividad.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(
            inicios,
            vec!["2026-12-07 02:00:00", "2026-12-06 02:00:00", "2026-12-05 02:00:00"]
        );
    }
}
