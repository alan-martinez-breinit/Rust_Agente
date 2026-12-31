//! Criterio de información duplicada del cubo «Inventario Autos».
//!
//! Un VIN no puede tener más de 1 unidad en Uds Existencia. Se suma la existencia por VIN, sucursal y compañía (igual
//! que en Venta Autos) y un grupo que suma más de 1 es duplicado. Las filas sin VIN no se evalúan.
//!
//! Calificación todo o nada por servidor: 10 si ningún grupo está duplicado; 5 si alguno lo está. El DMS promedia a sus
//! servidores y el cubo a sus DMS. El cálculo es el de Venta Autos (`crate::venta_autos::informacion_duplicada`); aquí
//! solo cambian la lectura (existencia, sin tipo de venta) y el texto de la regla.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_EXISTENCIA;
use crate::venta_autos::informacion_duplicada::{FilaDeUnidades, Veredicto, duplicados as duplicados_de_venta};

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Un VIN no puede tener más de 1 unidad en Uds Existencia: se suma la existencia por VIN, sucursal y compañía, y un grupo que suma más de 1 es duplicado. Las filas sin VIN no se evalúan. El servidor vale 10 si ningún grupo está duplicado y 5 si alguno lo está. El DMS y el cubo promedian.";

/// Dimensiones que se piden además del servidor: VIN, sucursal y compañía.
pub const DIMENSIONES: [&str; 3] = ["vin", "sucursal", "companias"];

/// Filas del cubo con su existencia, en el formato de filas de unidades de Venta Autos (sin tipo de venta). Devuelve
/// también si la lectura quedó completa.
pub async fn filas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeUnidades>, bool), String> {
    let mut dimensiones: Vec<&str> = vec![dimension_de_servidor];
    dimensiones.extend(DIMENSIONES);
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_EXISTENCIA,
        &dimensiones,
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .map(|fila| FilaDeUnidades {
            servidor: fila.valores.first().cloned().flatten(),
            vin: fila.valores.get(1).cloned().flatten(),
            sucursal: fila.valores.get(2).cloned().flatten(),
            companias: fila.valores.get(3).cloned().flatten(),
            tipo_de_venta: None,
            unidades: fila.unidades,
        })
        .collect();
    Ok((filas, completa))
}

/// Califica información duplicada de Inventario Autos por servidor, DMS y cubo (ver [`REGLA_TEXTO`]).
pub fn duplicados(filas: &[FilaDeUnidades], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let mut veredicto = duplicados_de_venta(filas, dms_de);
    let total: usize = veredicto.dms.iter().map(|d| d.servidores.len()).sum();
    let con_duplicado = veredicto
        .dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .filter(|s| !s.duplicados.is_empty())
        .count();
    veredicto.motivo = if total == 0 {
        "Sin VIN con existencia en el periodo.".to_string()
    } else if con_duplicado == 0 {
        format!("Ningún VIN suma más de 1 unidad de existencia en los {total} servidores.")
    } else {
        format!("{con_duplicado} de {total} servidores tienen un VIN con más de 1 unidad de existencia.")
    };
    veredicto
}
