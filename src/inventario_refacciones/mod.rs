//! Cubo «Inventario Refacciones».
//!
//! Criterios conectados a la corrida: homologación, nulos, formato de datos, información actualizada (tres campos de
//! fecha) y prefijos en dimensiones claves (ver cada módulo). El criterio de duplicados todavía no está conectado.

pub mod formato_datos;
pub mod homologacion;
pub mod informacion_actualizada;
pub mod nulos;
pub mod prefijos_claves;

use crate::backend::normalizar;

/// Nombres (sin acentos ni signos) con los que el cubo puede llamar al número de refacción.
const NOMBRES_DEL_NUMERO: [&str; 6] =
    ["NUMEROREFACCION", "NUMERODEREFACCION", "NOREFACCION", "NUMREFACCION", "NUMERODEPARTE", "CODIGOREFACCION"];
/// Si ninguno de esos existe, el número de refacción es el «Codigo Parte» del cubo.
const RESPALDO_DEL_NUMERO: &str = "CODIGOPARTE";

/// La dimensión del número de refacción: (slug, nombre) según el esquema del cliente, con el nombre exacto primero y el
/// «Codigo Parte» como respaldo. `None` si el cubo no trae ninguna; en ese caso el cubo no se evalúa para el cliente.
pub fn numero_de_refaccion(nombres: &[(String, String)]) -> Option<(String, String)> {
    let coincide = |candidato: &str| {
        nombres
            .iter()
            .find(|(slug, nombre)| normalizar(slug) == candidato || normalizar(nombre) == candidato)
            .cloned()
    };
    NOMBRES_DEL_NUMERO.iter().find_map(|candidato| coincide(*candidato)).or_else(|| coincide(RESPALDO_DEL_NUMERO))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nombres(pares: &[(&str, &str)]) -> Vec<(String, String)> {
        pares.iter().map(|(s, n)| (s.to_string(), n.to_string())).collect()
    }

    #[test]
    fn el_numero_de_refaccion_se_busca_por_nombre_y_cae_en_codigo_parte() {
        let con_numero = nombres(&[("codigo-parte", "Codigo Parte"), ("numero-refaccion", "Número Refacción")]);
        assert_eq!(numero_de_refaccion(&con_numero).expect("lo encuentra").0, "numero-refaccion");
        let solo_codigo = nombres(&[("refaccion", "Refaccion"), ("codigo-parte", "Codigo Parte")]);
        assert_eq!(numero_de_refaccion(&solo_codigo).expect("respaldo").0, "codigo-parte");
        assert!(numero_de_refaccion(&nombres(&[("refaccion", "Refaccion")])).is_none());
    }

    #[test]
    fn numero_de_parte_y_codigo_refaccion_cuentan_como_numero() {
        let numero_de_parte = nombres(&[("refaccion", "Refaccion"), ("numero-de-parte", "Numero de Parte")]);
        assert_eq!(numero_de_refaccion(&numero_de_parte).expect("numero de parte").0, "numero-de-parte");
        let codigo_refaccion = nombres(&[("codigo-refaccion", "Codigo Refaccion"), ("codigo-parte", "Codigo Parte")]);
        assert_eq!(numero_de_refaccion(&codigo_refaccion).expect("codigo refaccion").0, "codigo-refaccion");
    }
}
