//! Criterio «Formateo de datos default» del cubo «Finanzas» (skill `Finanzas/6-formateo-de-datos-default` y la global
//! `Global/formateo-de-datos-default`). Dos revisiones:
//! - **6.1 Demás dimensiones vacías = NA.** Toda dimensión que no sea homologada (Compañía y Sucursal) ni obligatoria debe
//!   valer «NA» cuando no tiene dato: nulo o en blanco es error. El `*NA` es del criterio de Nulls. Este cubo no lleva la
//!   revisión de fechas por omisión (1900-01-01).
//! - **6.2 Obligatorios: Cuenta Contable y Niveles de Cuenta Contable.** Deben venir siempre llenos: nulo, en blanco o «NA»
//!   es error. Los Niveles son las dimensiones «Cuenta Contable Nivel 1» a «6» (o «Cuenta Contable 1» a «6»).
//!
//! Se revisan las filas con Saldo Final distinto de 0 del mes más reciente, en todas las dimensiones del cubo menos el
//! servidor y las de tiempo; se leen una sola vez y las comparte el criterio de Nulls. Todo o nada por servidor: 10 si todos
//! sus campos cumplen y 5 si alguno falla; el DMS promedia a sus servidores y el cubo a sus DMS. Reutiliza la regla y los
//! roles de CxC (`cxc::formateo_default`).

use std::collections::BTreeMap;

use crate::backend::normalizar;
use crate::finanzas::DIMENSIONES_DE_TIEMPO;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de_con_regla};
pub use crate::cxc::formateo_default::{Rol, problema};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Las dimensiones del cubo (excepto Compañía y Sucursal) no deben venir nulas ni en blanco: lo vacío debe guardarse como NA. Cuenta Contable y sus Niveles deben venir siempre llenos (ni vacío ni NA). Se revisan las filas del mes más reciente con Saldo Final distinto de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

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
    const HOMOLOGADAS: [&str; 4] = ["COMPANIA", "COMPANIAS", "RAZONSOCIAL", "SUCURSAL"];
    const OBLIGATORIAS: [&str; 13] = [
        "CUENTACONTABLE",
        "CUENTACONTABLENIVEL1",
        "CUENTACONTABLENIVEL2",
        "CUENTACONTABLENIVEL3",
        "CUENTACONTABLENIVEL4",
        "CUENTACONTABLENIVEL5",
        "CUENTACONTABLENIVEL6",
        "CUENTACONTABLE1",
        "CUENTACONTABLE2",
        "CUENTACONTABLE3",
        "CUENTACONTABLE4",
        "CUENTACONTABLE5",
        "CUENTACONTABLE6",
    ];
    let claves = [normalizar(slug), normalizar(nombre)];
    let es = |lista: &[&str]| claves.iter().any(|clave| lista.contains(&clave.as_str()));
    if es(&OBLIGATORIAS) {
        Rol::ObligatoriaTexto
    } else if es(&HOMOLOGADAS) {
        Rol::Homologada
    } else {
        Rol::Demas
    }
}

/// Califica el formateo de Finanzas por servidor, DMS y cubo. `campos` son las dimensiones leídas (las mismas de Nulls) y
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
        "Finanzas",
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
            ("Cuenta Contable".to_string(), Rol::ObligatoriaTexto),
            ("Cuenta Contable Nivel 2".to_string(), Rol::ObligatoriaTexto),
            ("Gasto".to_string(), Rol::Demas),
        ])
    }

    fn todo_bien() -> Vec<CampoAdicional> {
        vec![
            campo("Compañía", None),
            campo("Cuenta Contable", Some("1100-001")),
            campo("Cuenta Contable Nivel 2", Some("1100")),
            campo("Gasto", Some("NA")),
        ]
    }

    #[test]
    fn los_roles_salen_del_slug_o_del_nombre() {
        assert_eq!(rol_de("cuenta-contable", "Cuenta Contable"), Rol::ObligatoriaTexto);
        assert_eq!(rol_de("cuenta-contable-nivel-3", "Cuenta Contable Nivel 3"), Rol::ObligatoriaTexto);
        assert_eq!(rol_de("cuenta-contable-5", "Cuenta Contable 5"), Rol::ObligatoriaTexto);
        assert_eq!(rol_de("compania", "Compania"), Rol::Homologada);
        assert_eq!(rol_de("razon-social", "Razon Social"), Rol::Homologada);
        assert_eq!(rol_de("sucursal", "Sucursal"), Rol::Homologada);
        assert_eq!(rol_de("area-de-negocio", "Area de Negocio"), Rol::Demas);
        assert_eq!(rol_de("rubro", "Rubro"), Rol::Demas);
    }

    #[test]
    fn todo_bien_vale_diez_y_las_homologadas_no_se_revisan() {
        assert_eq!(formateo(&todo_bien(), &roles(), &dms()).calificacion, 10.0);
    }

    #[test]
    fn la_cuenta_contable_y_sus_niveles_no_admiten_vacio_ni_na() {
        let mut campos = todo_bien();
        campos[1] = campo("Cuenta Contable", None);
        let veredicto = formateo(&campos, &roles(), &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Cuenta Contable"));

        let mut campos = todo_bien();
        campos[2] = campo("Cuenta Contable Nivel 2", Some("NA"));
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 5.0);
    }

    #[test]
    fn una_dimension_demas_vacia_debe_ser_na() {
        let mut campos = todo_bien();
        campos[3] = campo("Gasto", None);
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 5.0);
        campos[3] = campo("Gasto", Some("*NA"));
        assert_eq!(formateo(&campos, &roles(), &dms()).calificacion, 10.0);
    }

    #[test]
    fn se_leen_todas_las_dimensiones_menos_servidor_y_tiempo() {
        let nombres: Vec<(String, String)> = [
            ("servidor", "Servidor"),
            ("mes", "Mes"),
            ("mes-letra", "Mes Letra"),
            ("rubro", "Rubro"),
            ("cuenta-contable", "Cuenta Contable"),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
        let slugs: Vec<String> = dimensiones_a_revisar(&nombres, "servidor").into_iter().map(|(s, _)| s).collect();
        assert_eq!(slugs, vec!["rubro", "cuenta-contable"]);
    }
}
