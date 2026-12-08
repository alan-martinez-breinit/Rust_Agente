//! Regla de calificación del Criterio 1: 10, 5 o 0.
//!
//! Única responsabilidad: decidir los puntos de una ejecución. No consulta la
//! red ni escribe archivos.

use chrono::NaiveDate;

use super::api_del_backend::TareaDeEjecucion;
use super::calendario::{fecha_de_carga, formatear_dia, leer_momento};

/// Una ejecución terminada (no está en curso ni pendiente).
pub(crate) fn esta_terminada(tarea: &TareaDeEjecucion) -> bool {
    !tarea.esta_en_curso && !tarea.estatus_de_terminacion.eq_ignore_ascii_case("pending")
}

/// Momento en que terminó la ejecución: `last_activity` si viene, si no el
/// inicio de la actividad (en esta instalación `last_activity` suele venir vacío).
pub(crate) fn momento_de_terminacion(tarea: &TareaDeEjecucion) -> Option<chrono::NaiveDateTime> {
    tarea
        .ultima_actividad
        .as_deref()
        .and_then(leer_momento)
        .or_else(|| tarea.inicio_de_la_actividad.as_deref().and_then(leer_momento))
}

/// Califica la última ejecución terminada: 10 si queda al día, 5 si terminó
/// con error, 0 en cualquier otro caso. Devuelve también el motivo legible.
pub(crate) fn calificar_ultima_ejecucion(
    ultima: Option<&TareaDeEjecucion>,
    dia_habil_anterior: Option<NaiveDate>,
) -> (u8, String) {
    let Some(ejecucion) = ultima else {
        return (
            0,
            "Sin ejecuciones terminadas antes de las 8:00 a.m.".to_string(),
        );
    };

    let estatus = ejecucion.estatus_de_terminacion.trim().to_lowercase();
    if estatus == "fail" {
        return (5, "La última ejecución terminó con error.".to_string());
    }
    if estatus != "success" {
        return (
            0,
            format!(
                "No se reconoce el estatus «{}» de la última ejecución.",
                ejecucion.estatus_de_terminacion
            ),
        );
    }

    let Some(carga_hasta) = ejecucion
        .fin_del_rango_de_carga
        .as_deref()
        .and_then(fecha_de_carga)
    else {
        return (
            0,
            "No queda al día: la ejecución no reporta hasta qué día cargó.".to_string(),
        );
    };

    match dia_habil_anterior {
        Some(esperado) if carga_hasta >= esperado => (
            10,
            format!(
                "Queda al día: la carga llegó hasta {}.",
                formatear_dia(carga_hasta)
            ),
        ),
        Some(esperado) => (
            0,
            format!(
                "No queda al día: la carga llegó hasta {} y se esperaba {}.",
                formatear_dia(carga_hasta),
                formatear_dia(esperado)
            ),
        ),
        None => (0, "No se pudo calcular el día hábil anterior.".to_string()),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use chrono::NaiveDate;

    fn ejecucion(estatus: &str, carga_hasta: Option<&str>) -> TareaDeEjecucion {
        TareaDeEjecucion {
            identificador: Some("15635666".to_string()),
            nombre_de_la_tarea: Some("Venta Autos - prueba".to_string()),
            servidor: Some("Quiter".to_string()),
            origen_dms: Some("TXT".to_string()),
            estatus_de_terminacion: estatus.to_string(),
            esta_en_curso: false,
            registros_insertados: Some(10),
            inicio_de_la_actividad: Some("2026-12-07 03:00:00".to_string()),
            ultima_actividad: None,
            fin_del_rango_de_carga: carga_hasta.map(str::to_string),
        }
    }

    fn dia_habil() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 6).expect("fecha válida")
    }

    #[test]
    fn sin_ejecuciones_vale_cero() {
        assert_eq!(calificar_ultima_ejecucion(None, Some(dia_habil())).0, 0);
    }

    #[test]
    fn un_error_vale_cinco() {
        let tarea = ejecucion("fail", Some("2026-12-06 00:00:00"));
        assert_eq!(
            calificar_ultima_ejecucion(Some(&tarea), Some(dia_habil())).0,
            5
        );
    }

    #[test]
    fn una_carga_al_dia_vale_diez() {
        let tarea = ejecucion("success", Some("2026-12-07 00:00:00"));
        assert_eq!(
            calificar_ultima_ejecucion(Some(&tarea), Some(dia_habil())).0,
            10
        );
    }

    #[test]
    fn una_carga_atrasada_vale_cero() {
        let tarea = ejecucion("success", Some("2026-11-30 00:00:00"));
        assert_eq!(
            calificar_ultima_ejecucion(Some(&tarea), Some(dia_habil())).0,
            0
        );
    }

    #[test]
    fn un_exito_sin_rango_de_carga_vale_cero() {
        let tarea = ejecucion("success", None);
        assert_eq!(
            calificar_ultima_ejecucion(Some(&tarea), Some(dia_habil())).0,
            0
        );
    }
}
