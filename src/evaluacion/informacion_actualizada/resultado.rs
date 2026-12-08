//! Resultado del Criterio 1 y su persistencia en disco.
//!
//! Única responsabilidad: dar forma al resultado —cliente → DMS → ERP → tarea →
//! ejecuciones— y escribirlo en
//! `evaluaciones/venta autos/informacion actualizada/<CLIENTE>.json`.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;

/// Carpetas de salida del criterio.
const RUTA_DE_LA_EVALUACION: [&str; 3] = ["evaluaciones", "venta autos", "informacion actualizada"];

/// Una ejecución de la tarea. La marcada con `calificada` es la que decide los
/// puntos de la tarea (la más reciente terminada antes de las 8:00 a.m.).
#[derive(Serialize)]
pub(crate) struct EjecucionDeLaTarea {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) inicio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) fin: Option<String>,
    pub(crate) estatus: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) carga_hasta: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) registros_insertados: Option<i64>,
    pub(crate) calificada: bool,
}

/// Una tarea del ERP con todas sus ejecuciones (más reciente primero).
#[derive(Serialize)]
pub(crate) struct TareaEvaluada {
    pub(crate) tarea: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) servidor: Option<String>,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) ejecuciones: Vec<EjecucionDeLaTarea>,
}

/// Un ERP del DMS, con sus tareas.
#[derive(Serialize)]
pub(crate) struct ErpEvaluado {
    pub(crate) erp: String,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) tareas: Vec<TareaEvaluada>,
}

/// Un DMS del cliente, con sus ERP.
#[derive(Serialize)]
pub(crate) struct DmsEvaluado {
    pub(crate) dms: String,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) erps: Vec<ErpEvaluado>,
}

/// Resultado del Criterio 1 para un cliente y el cubo «Venta Autos».
#[derive(Serialize)]
pub(crate) struct EvaluacionDeInformacionActualizada {
    pub(crate) cliente: String,
    pub(crate) cubo: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cuenta_del_backend: Option<String>,
    pub(crate) dia_evaluado: String,
    pub(crate) hora_de_corte: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dia_habil_anterior: Option<String>,
    pub(crate) calificacion_del_cubo: u8,
    pub(crate) resultado_del_flujo: String,
    pub(crate) dms: Vec<DmsEvaluado>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) nota: Option<String>,
}

/// Escribe la evaluación en la carpeta del criterio y devuelve la ruta.
pub(crate) fn guardar(
    identificador_del_cliente: &str,
    evaluacion: &EvaluacionDeInformacionActualizada,
) -> Result<PathBuf, String> {
    let directorio = ruta_de_la_evaluacion();
    fs::create_dir_all(&directorio).map_err(|error| {
        format!(
            "No se pudo crear '{}': {error}",
            directorio.display()
        )
    })?;

    let ruta = directorio.join(format!("{identificador_del_cliente}.json"));
    let contenido = serde_json::to_string_pretty(evaluacion)
        .map_err(|error| format!("No se pudo serializar la evaluación: {error}"))?;
    fs::write(&ruta, contenido)
        .map_err(|error| format!("No se pudo escribir '{}': {error}", ruta.display()))?;

    Ok(ruta)
}

fn ruta_de_la_evaluacion() -> PathBuf {
    let mut ruta = PathBuf::new();
    for parte in RUTA_DE_LA_EVALUACION {
        ruta.push(parte);
    }
    ruta
}
