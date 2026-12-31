//! Criterio de formato de datos del cubo «Inventario Refacciones».
//!
//! Es la misma regla que en Venta Autos (ver [`crate::venta_autos::formato_datos`]): se revisan los campos cuyo nombre
//! contiene «FECHA» (AAAA-MM-DD o 1900-01-01), y cada servidor vale 10 si todos cumplen y 5 si alguno no. Se agregan dos
//! campos **llenos obligatoriamente**: Fecha Alta Refacción y Número Refacción (sin nulo, vacío, «NA», «*NA» ni
//! «NULL»). Los valores se leen con el indicador de existencia del cubo (`existencia`), en [`datos`].

pub mod datos;

pub use crate::venta_autos::formato_datos::{Campo, Observacion, Veredicto, es_campo_de_fecha};
use crate::venta_autos::formato_datos::formato_de_datos_con;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Se revisan los campos cuyo nombre contiene FECHA: deben traer una fecha AAAA-MM-DD o 1900-01-01. Fecha Alta Refacción y Número Refacción son obligatorios: deben venir llenos (sin nulo, vacío, NA ni *NA). El servidor vale 10 si todos cumplen y 5 si alguno no.";

/// `true` si el campo debe venir lleno: Fecha Alta Refacción o el Número Refacción del cubo (`numero_slug`, ver
/// [`super::numero_de_refaccion`]).
pub fn es_obligatorio(campo: &Campo, numero_slug: Option<&str>) -> bool {
    crate::backend::normalizar(&campo.slug) == "FECHAALTAREFACCION"
        || crate::backend::normalizar(&campo.nombre) == "FECHAALTAREFACCION"
        || numero_slug.is_some_and(|slug| slug == campo.slug)
}

/// Califica el formato de datos de Inventario Refacciones por servidor, DMS y cubo.
pub fn formato_de_datos(
    observaciones: &[Observacion],
    dms_de: &std::collections::BTreeMap<String, String>,
    numero_slug: Option<&str>,
) -> Veredicto {
    formato_de_datos_con(observaciones, dms_de, "Inventario Refacciones", &|campo| es_obligatorio(campo, numero_slug))
}

#[cfg(test)]
mod pruebas {
    use std::collections::BTreeMap;

    use super::*;

    fn campo(slug: &str, nombre: &str) -> Campo {
        Campo { slug: slug.to_string(), nombre: nombre.to_string() }
    }

    fn obs(slug: &str, nombre: &str, valor: Option<&str>) -> Observacion {
        Observacion { servidor: "A".to_string(), campo: campo(slug, nombre), valor: valor.map(str::to_string) }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "X".to_string())])
    }

    #[test]
    fn fecha_alta_y_numero_son_obligatorios_y_otros_campos_no() {
        assert!(es_obligatorio(&campo("fecha-alta-refaccion", "Fecha Alta Refaccion"), None));
        assert!(es_obligatorio(&campo("numero-refaccion", "Número Refacción"), Some("numero-refaccion")));
        assert!(!es_obligatorio(&campo("fecha-ult-venta", "Fecha Ult Venta"), Some("numero-refaccion")));
        assert!(!es_obligatorio(&campo("marca-sucursal", "Marca Sucursal"), None));
    }

    #[test]
    fn un_numero_de_refaccion_con_na_baja_al_servidor_aunque_las_fechas_esten_bien() {
        let observaciones = vec![
            obs("fecha-alta-refaccion", "Fecha Alta Refaccion", Some("2026-01-05")),
            obs("numero-refaccion", "Número Refacción", Some("*NA")),
        ];
        let veredicto = formato_de_datos(&observaciones, &dms(), Some("numero-refaccion"));
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Número Refacción"));
    }

    #[test]
    fn una_fecha_de_alta_nula_baja_y_con_fecha_valida_y_numero_lleno_vale_diez() {
        let mal = vec![obs("fecha-alta-refaccion", "Fecha Alta Refaccion", None)];
        assert_eq!(formato_de_datos(&mal, &dms(), None).calificacion, 5.0);
        let bien = vec![
            obs("fecha-alta-refaccion", "Fecha Alta Refaccion", Some("2026-01-05")),
            obs("numero-refaccion", "Número Refacción", Some("A-123")),
        ];
        assert_eq!(formato_de_datos(&bien, &dms(), Some("numero-refaccion")).calificacion, 10.0);
    }
}
