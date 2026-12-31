//! Criterio «Formateo de datos default» del cubo «CxC» (skill `CxC/5-formateo-de-datos-default` y la global
//! `Global/formateo-de-datos-default`).
//!
//! Tres revisiones:
//! - **5.1 Fecha Venc vacía = 1900-01-01.** Cuando no hay fecha de vencimiento debe guardarse 1900-01-01: nulo, en blanco,
//!   «NA» u otra fecha de relleno (de antes de 1900) es error.
//! - **5.2 Demás dimensiones vacías = NA.** Toda otra dimensión que no sea de las homologadas (Compañía, Sucursal y Área de
//!   Negocio) ni de las anteriores debe valer «NA» cuando no tiene dato; nulo o en blanco es error. El `*NA` es del
//!   criterio de Nulls.
//! - **5.3 Obligatorios: Folio, Cliente y Fecha.** Deben venir siempre llenos: nulo, en blanco o «NA» es error; en Fecha,
//!   1900-01-01 también cuenta como vacío.
//!
//! No se excluye ninguna fila. Se revisan todas las dimensiones del cubo menos el servidor y las de tiempo; se leen una sola
//! vez y las comparte el criterio de Nulls. Calificación todo o nada por servidor, como en los demás cubos: 10 si todos sus
//! campos cumplen y 5 si alguno falla; el DMS promedia a sus servidores y el cubo a sus DMS (la skill propone
//! 10 × (1 − afectados / revisados); no se usó). Reutiliza la calificación de Inventario Autos
//! (`inventario_autos::nulos::nulos_de_con_regla`).

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::cxc::DIMENSIONES_DE_TIEMPO;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de_con_regla};
use crate::venta_autos::homologacion::VALOR_VACIO;
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Qué se le pide a un campo en este criterio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rol {
    /// Compañía, Sucursal y Área de Negocio: las revisa Homologación; aquí no se revisan.
    Homologada,
    /// Folio y Cliente: deben venir llenos (ni vacío ni «NA»).
    ObligatoriaTexto,
    /// Fecha: debe venir llena (ni vacío, ni «NA», ni 1900-01-01).
    ObligatoriaFecha,
    /// Fecha Venc: sin fecha debe valer 1900-01-01.
    FechaPorOmision,
    /// Las demás dimensiones: vacío debe guardarse como «NA».
    Demas,
}

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Fecha Venc sin fecha debe valer 1900-01-01 (nulo, en blanco, NA u otra fecha de relleno es error). Las demás dimensiones del cubo (excepto Compañía, Sucursal y Área de Negocio) no deben venir nulas ni en blanco: lo vacío debe guardarse como NA. Folio, Cliente y Fecha deben venir siempre llenos (ni vacío ni NA; en Fecha tampoco 1900-01-01). No se excluye ninguna fila. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Las dimensiones que se revisan: todas las del cubo menos el servidor y las de tiempo, en el orden del esquema. Cada una
/// es (slug, nombre).
pub fn dimensiones_a_revisar(nombres: &[(String, String)], dimension_de_servidor: &str) -> Vec<(String, String)> {
    nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor && !DIMENSIONES_DE_TIEMPO.contains(&slug.as_str()))
        .cloned()
        .collect()
}

/// El rol de una dimensión según su slug o su nombre en el cubo («Compañía» también puede llamarse «Razón social»).
pub fn rol_de(slug: &str, nombre: &str) -> Rol {
    const HOMOLOGADAS: [&str; 5] = ["COMPANIA", "COMPANIAS", "RAZONSOCIAL", "SUCURSAL", "AREADENEGOCIO"];
    const OBLIGATORIAS_DE_TEXTO: [&str; 3] = ["FOLIO", "CLIENTE", "CLIENTES"];
    const OBLIGATORIAS_DE_FECHA: [&str; 1] = ["FECHA"];
    const FECHAS_POR_OMISION: [&str; 2] = ["FECHAVENC", "FECHAVENCIMIENTO"];
    let claves = [normalizar(slug), normalizar(nombre)];
    let es = |lista: &[&str]| claves.iter().any(|clave| lista.contains(&clave.as_str()));
    if es(&FECHAS_POR_OMISION) {
        Rol::FechaPorOmision
    } else if es(&OBLIGATORIAS_DE_FECHA) {
        Rol::ObligatoriaFecha
    } else if es(&OBLIGATORIAS_DE_TEXTO) {
        Rol::ObligatoriaTexto
    } else if es(&HOMOLOGADAS) {
        Rol::Homologada
    } else {
        Rol::Demas
    }
}

fn es_na(texto: &str) -> bool {
    matches!(texto.to_uppercase().as_str(), "NA" | "N/A")
}

/// `true` si el texto es la fecha por omisión (1900-01-01), con o sin hora.
fn es_fecha_por_omision(texto: &str) -> bool {
    texto.starts_with("1900-01-01") || texto.starts_with("1900/01/01")
}

/// `true` si el texto es una fecha de relleno distinta de 1900-01-01 (de antes de 1900: 0001-01-01, 1899-12-30…).
fn es_otra_fecha_de_relleno(texto: &str) -> bool {
    !es_fecha_por_omision(texto) && texto.get(0..4).and_then(|anio| anio.parse::<i32>().ok()).is_some_and(|anio| anio < 1900)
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
        Rol::ObligatoriaTexto => {
            if vacio {
                Some(VALOR_VACIO.to_string())
            } else if texto.is_some_and(es_na) {
                Some("NA".to_string())
            } else {
                None
            }
        }
        Rol::ObligatoriaFecha => {
            if vacio {
                Some(VALOR_VACIO.to_string())
            } else if texto.is_some_and(es_na) {
                Some("NA".to_string())
            } else {
                texto.filter(|t| es_fecha_por_omision(t) || es_otra_fecha_de_relleno(t)).map(str::to_string)
            }
        }
        Rol::FechaPorOmision => {
            if vacio {
                Some(VALOR_VACIO.to_string())
            } else if texto.is_some_and(es_na) {
                Some("NA".to_string())
            } else {
                texto.filter(|t| es_otra_fecha_de_relleno(t)).map(str::to_string)
            }
        }
    }
}

/// Califica el formateo de CxC por servidor, DMS y cubo. `campos` son las dimensiones leídas (las mismas de Nulls) y
/// `roles` dice el rol de cada una por nombre. Las homologadas no se revisan.
pub fn formateo(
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
        "CxC",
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
            ("Folio".to_string(), Rol::ObligatoriaTexto),
            ("Fecha".to_string(), Rol::ObligatoriaFecha),
            ("Fecha Venc".to_string(), Rol::FechaPorOmision),
            ("Telefono".to_string(), Rol::Demas),
        ])
    }

    fn todo_bien() -> Vec<CampoAdicional> {
        vec![
            campo("Compañía", None),
            campo("Folio", Some("F-100")),
            campo("Fecha", Some("2026-12-16")),
            campo("Fecha Venc", Some("1900-01-01")),
            campo("Telefono", Some("NA")),
        ]
    }

    #[test]
    fn los_roles_salen_del_slug_o_del_nombre() {
        assert_eq!(rol_de("folio", "Folio"), Rol::ObligatoriaTexto);
        assert_eq!(rol_de("clientes", "Clientes"), Rol::ObligatoriaTexto);
        assert_eq!(rol_de("fecha", "Fecha"), Rol::ObligatoriaFecha);
        assert_eq!(rol_de("fecha-venc", "Fecha Venc"), Rol::FechaPorOmision);
        assert_eq!(rol_de("area-de-negocio", "Area de Negocio"), Rol::Homologada);
        assert_eq!(rol_de("razon-social", "Razón Social"), Rol::Homologada);
        assert_eq!(rol_de("fecha-venc-2", "Fecha Venc 2"), Rol::Demas);
        assert_eq!(rol_de("fec-finop", "Fec_finOP"), Rol::Demas);
    }

    #[test]
    fn todo_bien_vale_diez_y_las_homologadas_no_se_revisan() {
        assert_eq!(formateo(&todo_bien(), &roles(), &dms()).calificacion, 10.0);
    }

    #[test]
    fn fecha_venc_sin_fecha_debe_ser_1900_01_01() {
        assert!(problema(Rol::FechaPorOmision, Some("1900-01-01")).is_none());
        assert!(problema(Rol::FechaPorOmision, Some("2026-03-05")).is_none());
        assert!(problema(Rol::FechaPorOmision, None).is_some());
        assert!(problema(Rol::FechaPorOmision, Some("  ")).is_some());
        assert_eq!(problema(Rol::FechaPorOmision, Some("NA")).as_deref(), Some("NA"));
        assert_eq!(problema(Rol::FechaPorOmision, Some("0001-01-01")).as_deref(), Some("0001-01-01"));
        assert_eq!(problema(Rol::FechaPorOmision, Some("1899-12-30")).as_deref(), Some("1899-12-30"));
    }

    #[test]
    fn la_fecha_obligatoria_no_admite_vacio_na_ni_1900() {
        assert!(problema(Rol::ObligatoriaFecha, Some("2026-12-16")).is_none());
        assert!(problema(Rol::ObligatoriaFecha, None).is_some());
        assert_eq!(problema(Rol::ObligatoriaFecha, Some("NA")).as_deref(), Some("NA"));
        assert_eq!(problema(Rol::ObligatoriaFecha, Some("1900-01-01")).as_deref(), Some("1900-01-01"));
        assert_eq!(problema(Rol::ObligatoriaFecha, Some("1900-01-01 00:00:00")).as_deref(), Some("1900-01-01 00:00:00"));
    }

    #[test]
    fn folio_y_cliente_obligatorios_no_admiten_vacio_ni_na() {
        assert!(problema(Rol::ObligatoriaTexto, None).is_some());
        assert_eq!(problema(Rol::ObligatoriaTexto, Some("NA")).as_deref(), Some("NA"));
        assert!(problema(Rol::ObligatoriaTexto, Some("F-100")).is_none());
    }

    #[test]
    fn una_dimension_demas_vacia_debe_ser_na_y_el_star_na_no_cuenta() {
        assert!(problema(Rol::Demas, None).is_some());
        assert!(problema(Rol::Demas, Some("NA")).is_none());
        assert!(problema(Rol::Demas, Some("*NA")).is_none());
    }

    #[test]
    fn cualquier_campo_mal_baja_el_servidor_a_cinco() {
        let mut campos = todo_bien();
        campos[2] = campo("Fecha", Some("1900-01-01"));
        let veredicto = formateo(&campos, &roles(), &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Fecha"), "{}", veredicto.dms[0].servidores[0].nota);

        let mut campos = todo_bien();
        campos[4] = campo("Telefono", None);
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 5.0);
    }

    #[test]
    fn se_leen_todas_las_dimensiones_menos_servidor_y_tiempo() {
        let nombres: Vec<(String, String)> = [
            ("servidor", "Servidor"),
            ("dia", "Dia"),
            ("nombre-mes", "Nombre Mes"),
            ("folio", "Folio"),
            ("telefono", "Telefono"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let slugs: Vec<String> = dimensiones_a_revisar(&nombres, "servidor").into_iter().map(|(s, _)| s).collect();
        assert_eq!(slugs, vec!["folio", "telefono"]);
    }
}
