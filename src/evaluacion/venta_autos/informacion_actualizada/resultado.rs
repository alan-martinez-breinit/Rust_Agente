//! Resultado del Criterio 1 y su persistencia en disco.
//!
//! Única responsabilidad: dar forma al resultado —cliente → DMS → servidor/ERP →
//! tarea → ejecuciones— y escribirlo en
//! `evaluacion/venta autos/informacion actualizada/<CLIENTE>.json`.

use std::fs;
use std::path::PathBuf;

use serde::Serialize;

/// Carpetas de salida del criterio.
const RUTA_DE_LA_EVALUACION: [&str; 3] = ["evaluaciones", "venta autos", "informacion actualizada"];

/// Una ejecución de la tarea, tal como la reporta el backend.
#[derive(Serialize, Clone)]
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
}

/// Una tarea del servidor, con todas sus ejecuciones (más reciente primero).
#[derive(Serialize, Clone)]
pub(crate) struct TareaEvaluada {
    pub(crate) tarea: String,
    pub(crate) ejecuciones: Vec<EjecucionDeLaTarea>,
}

/// Un servidor/ERP del DMS, con su veredicto de frescura (Artus) y sus tareas
/// (backend).
#[derive(Serialize)]
pub(crate) struct ServidorEvaluado {
    pub(crate) servidor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) erp: Option<String>,
    /// `date_key` más reciente observado en Artus para este servidor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) date_key: Option<String>,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) tareas: Vec<TareaEvaluada>,
}

/// Un DMS del cliente, con sus servidores/ERP.
#[derive(Serialize)]
pub(crate) struct DmsEvaluado {
    pub(crate) dms: String,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) servidores: Vec<ServidorEvaluado>,
}

/// Resultado del Criterio 1 para un cliente y el cubo «Venta Autos».
#[derive(Serialize)]
pub(crate) struct EvaluacionDeInformacionActualizada {
    pub(crate) cliente: String,
    pub(crate) cubo: String,
    pub(crate) direccion_api: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) repositorio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cuenta_del_backend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dimension_de_servidor: Option<String>,
    /// Día de la corrida, en ISO (`2026-12-08`).
    pub(crate) dia_evaluado: String,
    /// `date_key` que debía alcanzar cada servidor (`2026/12/07`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) date_key_esperado: Option<String>,
    pub(crate) calificacion_del_cubo: u8,
    pub(crate) servidores_al_dia: usize,
    pub(crate) servidores_atrasados: usize,
    /// Consultas hechas a `query.php` de Artus: 1 si bastó la primera, 2 si hubo
    /// confirmación por lectura atrasada.
    pub(crate) lecturas_de_la_consulta: u8,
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
    fs::create_dir_all(&directorio)
        .map_err(|error| format!("No se pudo crear '{}': {error}", directorio.display()))?;

    let ruta = directorio.join(format!("{identificador_del_cliente}.json"));
    let contenido = serde_json::to_string_pretty(evaluacion)
        .map_err(|error| format!("No se pudo serializar la evaluación: {error}"))?;
    fs::write(&ruta, contenido)
        .map_err(|error| format!("No se pudo escribir '{}': {error}", ruta.display()))?;

    Ok(ruta)
}

/// Carpeta única del criterio, para que el preparador y el guardado no
/// mantengan dos copias de la misma ruta.
pub(crate) fn ruta_de_la_evaluacion() -> PathBuf {
    let mut ruta = PathBuf::new();
    for parte in RUTA_DE_LA_EVALUACION {
        ruta.push(parte);
    }
    ruta
}
