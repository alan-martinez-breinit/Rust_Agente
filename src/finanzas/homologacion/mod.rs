//! Criterio de homologación del cubo «Finanzas» (skill `Finanzas/2-homologacion`): Compañía y Sucursal llenas con sus
//! subatributos. Es el mismo examen de 10 puntos por DMS de Objetivos Servicio y Lealtad Predictivo
//! (`objetivo_servicios::homologacion`); aquí solo cambia la lectura: las filas del mes revisado con Saldo Final distinto de
//! 0 (una fila en ceros no es información y no debe pesar en la homologación).

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_FINANZAS;
pub use crate::objetivo_servicios::homologacion::{Fila, Presentes, REGLA_TEXTO, homologacion_de};

/// Filas del cubo con servidor, Compañía y Sucursal y Saldo Final distinto de 0. Devuelve también si la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    presentes: Presentes,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<Fila>, bool), String> {
    let mut dimensiones = vec![dimension_de_servidor];
    dimensiones.extend(presentes.a_leer());
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_FINANZAS,
        &dimensiones,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 0.005)
        .map(|fila| {
            let (companias, sucursal) = presentes.repartir(&fila.valores);
            Fila {
                servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| "(sin servidor)".to_string()),
                companias,
                sucursal,
            }
        })
        .collect();
    Ok((filas, completa))
}
