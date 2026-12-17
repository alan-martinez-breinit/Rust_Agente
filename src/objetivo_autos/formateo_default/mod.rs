//! Criterio «Formateo de datos default» del cubo «Objetivos Autos» (skill `Objetivos_Autos/6-formateo-de-datos-default` y
//! la global `Global/formateo-de-datos-default`).
//!
//! Dos revisiones; este cubo no lleva la de fechas por omisión (1900-01-01):
//! - **6.1 Demás dimensiones vacías = NA.** Toda dimensión de texto que no sea de las homologadas (Compañía, Sucursal y
//!   Tipo de venta) debe valer «NA» cuando no tiene dato; nulo o en blanco es error. El `*NA` es del criterio de Nulls.
//! - **6.2 Obligatorios: Tipo de venta.** Debe venir siempre lleno: nulo, en blanco o «NA» es error.
//!
//! No se excluye ninguna fila (tampoco Intercambio). Las dimensiones son las mismas que lee el criterio de Nulls: se leen
//! una sola vez y los dos criterios las comparten.
//!
//! Calificación todo o nada por servidor, como en los demás cubos: 10 si todos sus campos cumplen y 5 si alguno falla. El
//! DMS promedia a sus servidores y el cubo a sus DMS (la skill propone 10 × (1 − afectados / revisados); no se usó).
//! Reutiliza la calificación de Inventario Autos (`inventario_autos::nulos::nulos_de_con_regla`).

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de_con_regla};
use crate::venta_autos::homologacion::VALOR_VACIO;
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Qué se le pide a un campo en este criterio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    /// Compañía y Sucursal: las revisa Homologación; aquí no se revisan.
    Homologada,
    /// Tipo de venta: debe venir lleno (ni vacío ni «NA»).
    Obligatoria,
    /// Las demás dimensiones: vacío debe guardarse como «NA».
    Demas,
}

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Las demás dimensiones de texto del cubo (excepto Compañía, Sucursal y Tipo de venta) no deben venir nulas ni en blanco: lo vacío debe guardarse como NA. Tipo de venta debe venir siempre lleno (ni vacío ni NA). No se excluye ninguna fila. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// El rol de una dimensión según su slug o su nombre en el cubo («Compañía» también puede llamarse «Razón social»).
pub fn rol_de(slug: &str, nombre: &str) -> Rol {
    const HOMOLOGADAS: [&str; 4] = ["COMPANIA", "COMPANIAS", "RAZONSOCIAL", "SUCURSAL"];
    // «Tipo Venta Serv/Most» es el Tipo de venta de Objetivos Servicio.
    const OBLIGATORIAS: [&str; 2] = ["TIPODEVENTA", "TIPOVENTASERVMOST"];
    let claves = [normalizar(slug), normalizar(nombre)];
    if claves.iter().any(|clave| OBLIGATORIAS.contains(&clave.as_str())) {
        Rol::Obligatoria
    } else if claves.iter().any(|clave| HOMOLOGADAS.contains(&clave.as_str())) {
        Rol::Homologada
    } else {
        Rol::Demas
    }
}

fn es_na(texto: &str) -> bool {
    matches!(texto.to_uppercase().as_str(), "NA" | "N/A")
}

/// El valor con el que falla el campo, o `None` si cumple.
pub fn problema(rol: Rol, valor: Option<&str>) -> Option<String> {
    let texto = valor.map(str::trim);
    let vacio = match texto {
        None => true,
        Some(texto) => texto.is_empty() || texto == VALOR_VACIO,
    };
    match rol {
        Rol::Homologada => None,
        Rol::Demas => vacio.then(|| VALOR_VACIO.to_string()),
        Rol::Obligatoria => {
            if vacio {
                Some(VALOR_VACIO.to_string())
            } else if texto.is_some_and(es_na) {
                Some("NA".to_string())
            } else {
                None
            }
        }
    }
}

/// Califica el formateo de Objetivos Autos por servidor, DMS y cubo. `campos` son las dimensiones leídas (las mismas de
/// Nulls) y `roles` dice el rol de cada una por nombre. Las homologadas no se revisan.
pub fn formateo(
    campos: &[CampoAdicional],
    roles: &BTreeMap<String, Rol>,
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    formateo_en("Objetivos Autos", campos, roles, dms_de)
}

/// Lo mismo que `formateo` para el cubo que se diga (Objetivos Servicio usa la misma calificación).
pub fn formateo_en(
    cubo: &str,
    campos: &[CampoAdicional],
    roles: &BTreeMap<String, Rol>,
    dms_de: &BTreeMap<String, String>,
) -> Veredicto {
    let revisados: Vec<CampoAdicional> =
        campos.iter().filter(|campo| roles.get(&campo.nombre) != Some(&Rol::Homologada)).cloned().collect();
    nulos_de_con_regla(
        &[],
        &[],
        &revisados,
        cubo,
        dms_de,
        &|nombre, valor| problema(roles.get(nombre).copied().unwrap_or(Rol::Demas), valor),
        ("campos mal formateados", "campos mal formateados"),
    )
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
            ("Tipo de Venta".to_string(), Rol::Obligatoria),
            ("Vendedor".to_string(), Rol::Demas),
        ])
    }

    #[test]
    fn los_roles_salen_del_slug_o_del_nombre() {
        assert_eq!(rol_de("tipo-de-venta", "Tipo de Venta"), Rol::Obligatoria);
        assert_eq!(rol_de("compania", "Compania"), Rol::Homologada);
        assert_eq!(rol_de("razon-social", "Razón Social"), Rol::Homologada);
        assert_eq!(rol_de("sucursal", "Sucursal"), Rol::Homologada);
        assert_eq!(rol_de("vendedor", "Vendedor"), Rol::Demas);
    }

    #[test]
    fn una_dimension_vacia_debe_ser_na_y_el_na_cumple() {
        assert!(problema(Rol::Demas, None).is_some());
        assert!(problema(Rol::Demas, Some("  ")).is_some());
        assert!(problema(Rol::Demas, Some("NA")).is_none());
        // El *NA es del criterio de Nulls: aquí no cuenta.
        assert!(problema(Rol::Demas, Some("*NA")).is_none());
        assert!(problema(Rol::Demas, Some("Juan")).is_none());
    }

    #[test]
    fn tipo_de_venta_obligatorio_no_admite_vacio_ni_na() {
        assert!(problema(Rol::Obligatoria, None).is_some());
        assert_eq!(problema(Rol::Obligatoria, Some("NA")).as_deref(), Some("NA"));
        assert!(problema(Rol::Obligatoria, Some("Menudeo")).is_none());
    }

    #[test]
    fn las_homologadas_no_se_revisan() {
        let campos = vec![campo("Compañía", None), campo("Tipo de Venta", Some("Menudeo")), campo("Vendedor", Some("NA"))];
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 10.0);
    }

    #[test]
    fn un_vendedor_nulo_o_un_tipo_de_venta_na_bajan_el_servidor_a_cinco() {
        let con_vendedor_nulo = vec![campo("Tipo de Venta", Some("Menudeo")), campo("Vendedor", None)];
        let veredicto = formateo(&con_vendedor_nulo, &roles(), &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("campos mal formateados en: "), "{}", veredicto.dms[0].servidores[0].nota);

        let con_tipo_na = vec![campo("Tipo de Venta", Some("NA")), campo("Vendedor", Some("NA"))];
        assert_eq!(formateo(&con_tipo_na, &roles(), &dms()).calificacion, 5.0);
    }
}
