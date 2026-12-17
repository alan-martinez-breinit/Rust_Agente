//! Criterio «Formateo de datos default» del cubo «Objetivos Servicio» (skill `Objetivos_Servicio/6-formateo-de-datos-default`
//! y la global `Global/formateo-de-datos-default`).
//!
//! Igual que en Objetivos Autos (`objetivo_autos::formateo_default`), con dos revisiones y sin la de fechas por omisión
//! (1900-01-01):
//! - **6.1 Demás dimensiones vacías = NA.** Toda dimensión de texto que no sea homologada (Compañía y Sucursal) ni
//!   obligatoria debe valer «NA» cuando no tiene dato; nulo o en blanco es error. El `*NA` es del criterio de Nulls.
//! - **6.2 Obligatorios: Tipo de Venta** (aquí «Tipo Venta Serv/Most»). Debe venir siempre lleno: nulo, en blanco o «NA»
//!   es error.
//!
//! Las dimensiones son las mismas que lee el criterio de Nulls y se leen una sola vez. Calificación todo o nada por
//! servidor: 10 si todos sus campos cumplen y 5 si alguno falla; el DMS promedia a sus servidores y el cubo a sus DMS.

use std::collections::BTreeMap;

use crate::inventario_autos::nulos::CampoAdicional;
pub use crate::objetivo_autos::formateo_default::{Rol, rol_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Las demás dimensiones de texto del cubo (excepto Compañía y Sucursal y el Tipo Venta Serv/Mostrador) no deben venir nulas ni en blanco: lo vacío debe guardarse como NA. Tipo Venta Serv/Mostrador debe venir siempre lleno (ni vacío ni NA). El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Califica el formateo de Objetivos Servicio por servidor, DMS y cubo. `campos` son las dimensiones leídas (las mismas de
/// Nulls) y `roles` dice el rol de cada una por nombre. Las homologadas no se revisan.
pub fn formateo(
    campos: &[CampoAdicional],
    roles: &BTreeMap<String, Rol>,
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    crate::objetivo_autos::formateo_default::formateo_en("Objetivos Servicio", campos, roles, dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn campo(nombre: &str, valor: Option<&str>) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: vec![FilaDeCampo { servidor: Some("A".to_string()), valor: valor.map(str::to_string), unidades: 1.0 }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string())])
    }

    fn roles() -> BTreeMap<String, Rol> {
        BTreeMap::from([
            ("Compañía".to_string(), Rol::Homologada),
            ("Tipo Venta Serv/Most".to_string(), rol_de("tipo-venta-serv-most", "Tipo Venta Serv/Most")),
            ("Asesor".to_string(), Rol::Demas),
        ])
    }

    #[test]
    fn el_tipo_venta_serv_most_es_obligatorio() {
        assert_eq!(rol_de("tipo-venta-serv-most", "Tipo Venta Serv/Most"), Rol::Obligatoria);
    }

    #[test]
    fn todo_bien_vale_diez_aunque_la_compania_venga_vacia() {
        let campos = vec![campo("Compañía", None), campo("Tipo Venta Serv/Most", Some("Servicio")), campo("Asesor", Some("NA"))];
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 10.0);
    }

    #[test]
    fn un_asesor_nulo_o_un_tipo_venta_na_bajan_el_servidor_a_cinco() {
        let con_asesor_nulo = vec![campo("Tipo Venta Serv/Most", Some("Servicio")), campo("Asesor", None)];
        assert_eq!(formateo(&con_asesor_nulo, &roles(), &dms()).calificacion, 5.0);

        let con_tipo_na = vec![campo("Tipo Venta Serv/Most", Some("NA")), campo("Asesor", Some("NA"))];
        assert_eq!(formateo(&con_tipo_na, &roles(), &dms()).calificacion, 5.0);
    }
}
