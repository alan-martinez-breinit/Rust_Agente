//! Formato de datos de «Venta vs inventario»: lo mismo que los demás cubos. Las dimensiones del cubo (menos el servidor y las de
//! tiempo) no deben venir nulas ni en blanco: lo vacío debe guardarse como «NA». Compañía y Sucursal son homologadas (las revisa
//! Homologación) y no se revisan aquí. Se revisan las filas con unidades en inventario distintas de 0. Todo o nada por servidor
//! (10 / 5); el DMS promedia a sus servidores y el cubo a sus DMS. Reutiliza la regla y los roles de CxC.

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de_con_regla};
pub use crate::cxc::formateo_default::{Rol, problema};
use crate::venta_autos::nulls_na_vacios::Veredicto;
use crate::venta_vs_inventario::DIMENSIONES_DE_TIEMPO;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Las dimensiones del cubo (excepto Compañía y Sucursal) no deben venir nulas ni en blanco: lo vacío debe guardarse como NA. Solo se evalúan las filas con unidades en inventario distintas de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// Las dimensiones que se revisan: todas las del cubo menos el servidor y las de tiempo, en el orden del esquema. Cada una
/// es (slug, nombre).
pub fn dimensiones_a_revisar(nombres: &[(String, String)], dimension_de_servidor: &str) -> Vec<(String, String)> {
    nombres
        .iter()
        .filter(|(slug, _)| slug != dimension_de_servidor && !DIMENSIONES_DE_TIEMPO.contains(&slug.as_str()))
        .cloned()
        .collect()
}

/// El rol de una dimensión según su slug o su nombre en el cubo: Compañía y Sucursal son homologadas; las demás, «vacío = NA».
pub fn rol_de(slug: &str, nombre: &str) -> Rol {
    const HOMOLOGADAS: [&str; 4] = ["COMPANIA", "COMPANIAS", "RAZONSOCIAL", "SUCURSAL"];
    let claves = [normalizar(slug), normalizar(nombre)];
    if claves.iter().any(|clave| HOMOLOGADAS.contains(&clave.as_str())) { Rol::Homologada } else { Rol::Demas }
}

/// Califica el formato de Venta vs inventario por servidor, DMS y cubo. `campos` son las dimensiones leídas (las mismas de Nulls).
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
        "Venta vs inventario",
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
        BTreeMap::from([("Compania".to_string(), Rol::Homologada), ("Vendedor".to_string(), Rol::Demas)])
    }

    #[test]
    fn compania_y_sucursal_son_homologadas_y_lo_demas_es_vacio_igual_na() {
        assert_eq!(rol_de("compania", "Compania"), Rol::Homologada);
        assert_eq!(rol_de("sucursal", "Sucursal"), Rol::Homologada);
        assert_eq!(rol_de("sucursal-inventario", "Sucursal Inventario"), Rol::Demas);
        assert_eq!(rol_de("vin", "VIN"), Rol::Demas);
    }

    #[test]
    fn las_homologadas_no_se_revisan_y_un_vacio_en_las_demas_baja_a_cinco() {
        let bien = vec![campo("Compania", None), campo("Vendedor", Some("NA"))];
        assert_eq!(formateo(&bien, &roles(), &dms()).calificacion, 10.0);
        let mal = vec![campo("Compania", None), campo("Vendedor", None)];
        assert_eq!(formateo(&mal, &roles(), &dms()).calificacion, 5.0);
    }

    #[test]
    fn se_leen_todas_las_dimensiones_menos_servidor_y_tiempo() {
        let nombres: Vec<(String, String)> =
            [("company", "Company"), ("dia", "Día"), ("mes", "Mes"), ("ano", "Año"), ("vin", "VIN"), ("sucursal", "Sucursal")]
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect();
        let slugs: Vec<String> = dimensiones_a_revisar(&nombres, "company").into_iter().map(|(s, _)| s).collect();
        assert_eq!(slugs, vec!["vin", "sucursal"]);
    }
}
