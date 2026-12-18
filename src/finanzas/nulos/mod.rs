//! Criterio «Nulls o *NA» del cubo «Finanzas» (skill `Finanzas/4-nulls-o-na`).
//!
//! La skill pide 11 dimensiones sin NULL ni *NA: Compañía, Sucursal, Marca Sucursal, Agrupador Nivel 1 a 4, Rubro, Rubro
//! Global, Reporte y Área de Negocio (lo que el usuario llamó «agrupado nivel del 1 al 4, rubro, rubro global, reporte, área
//! de negocio»). Además se revisan las dimensiones que usan los demás criterios del cubo —Cuenta Contable y sus Niveles
//! (Formato de datos)—. Una dimensión que el cubo del cliente no trae no se revisa.
//!
//! Se leen una sola vez, junto con las del Formato de datos (`formateo_default`), con el Saldo Final distinto de 0 del mes
//! revisado; aquí solo se eligen las que toca revisar. Ninguna debe traer nulo, vacío, «NULL» ni `*NA`; el «NA» sin
//! asterisco no es de este criterio (las cuentas con Reporte «NA» las revisa «Cuentas por mapear»). Todo o nada por
//! servidor: 10 si todas cumplen y 5 si alguna falla; el DMS promedia a sus servidores y el cubo a sus DMS.

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::normalizar;
use crate::inventario_autos::nulos::{CampoAdicional, nulos_de};
use crate::venta_autos::nulls_na_vacios::Veredicto;

/// Nombres (normalizados) de las dimensiones que se revisan.
const REVISADAS: [&str; 24] = [
    "COMPANIA",
    "COMPANIAS",
    "RAZONSOCIAL",
    "SUCURSAL",
    "MARCASUCURSAL",
    "AGRUPADORNIVEL1",
    "AGRUPADORNIVEL2",
    "AGRUPADORNIVEL3",
    "AGRUPADORNIVEL4",
    "RUBRO",
    "RUBROGLOBAL",
    "REPORTE",
    "AREADENEGOCIO",
    "AREANEGOCIO",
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
];

/// Las variantes «Cuenta Contable 4 a 6» (algunos cubos nombran así sus niveles).
const REVISADAS_EXTRA: [&str; 3] = ["CUENTACONTABLE4", "CUENTACONTABLE5", "CUENTACONTABLE6"];

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Compañía, Sucursal, Marca Sucursal, Agrupador Nivel 1 a 4, Rubro, Rubro Global, Reporte y Área de Negocio, y además Cuenta Contable y sus Niveles (las que usa el Formato de datos), no deben tener NULL, *NA ni vacíos (la dimensión que el cubo no trae no se revisa). Se revisan las filas del mes más reciente con Saldo Final distinto de 0. El servidor vale 10 si todo cumple y 5 si algo falla.";

/// `true` si la dimensión se revisa en este criterio, por su slug o su nombre en el cubo.
pub fn es_revisada(slug: &str, nombre: &str) -> bool {
    [normalizar(slug), normalizar(nombre)]
        .iter()
        .any(|clave| REVISADAS.contains(&clave.as_str()) || REVISADAS_EXTRA.contains(&clave.as_str()))
}

/// Los nombres de las dimensiones leídas (`por_leer`: slug y nombre) que se revisan aquí.
pub fn nombres_revisados(por_leer: &[(String, String)]) -> BTreeSet<String> {
    por_leer.iter().filter(|(slug, nombre)| es_revisada(slug, nombre)).map(|(_, nombre)| nombre.clone()).collect()
}

/// Califica nulos, *NA o vacíos de Finanzas por servidor, DMS y cubo. `campos` son las dimensiones leídas; solo cuentan las
/// que están en `revisados` (por nombre).
pub fn nulos(campos: &[CampoAdicional], revisados: &BTreeSet<String>, dms_de: &BTreeMap<String, String>) -> Veredicto {
    let elegidos: Vec<CampoAdicional> = campos.iter().filter(|campo| revisados.contains(&campo.nombre)).cloned().collect();
    nulos_de(&[], &[], &elegidos, "Finanzas", dms_de)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::inventario_autos::nulos::FilaDeCampo;

    fn par(slug: &str, nombre: &str) -> (String, String) {
        (slug.to_string(), nombre.to_string())
    }

    fn campo(nombre: &str, valor: Option<&str>) -> CampoAdicional {
        CampoAdicional {
            nombre: nombre.to_string(),
            filas: vec![FilaDeCampo { servidor: Some("A".to_string()), valor: valor.map(str::to_string), unidades: 1.0 }],
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("A".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn se_revisan_las_de_la_skill_y_las_cuentas_contables() {
        let por_leer = vec![
            par("compania", "Compania"),
            par("sucursal", "Sucursal"),
            par("marca-sucursal", "Marca Sucursal"),
            par("agrupador-nivel-1", "Agrupador Nivel 1"),
            par("agrupador-nivel-4", "Agrupador Nivel 4"),
            par("rubro", "Rubro"),
            par("rubro-global", "Rubro Global"),
            par("reporte", "Reporte"),
            par("area-de-negocio", "Area de Negocio"),
            par("area-negocio", "Area Negocio"),
            par("cuenta-contable", "Cuenta Contable"),
            par("cuenta-contable-nivel-6", "Cuenta Contable Nivel 6"),
            par("cuenta-contable-5", "Cuenta Contable 5"),
            par("gasto", "Gasto"),
            par("ajuste-contable", "Ajuste Contable"),
            par("fec-finop", "Fec_finOP"),
            par("sub-area-de-negocio", "Sub Area de Negocio"),
        ];
        let revisados = nombres_revisados(&por_leer);
        assert_eq!(revisados.len(), 13);
        assert!(revisados.contains("Agrupador Nivel 4") && revisados.contains("Cuenta Contable 5"));
        assert!(!revisados.contains("Gasto") && !revisados.contains("Sub Area de Negocio"));
    }

    #[test]
    fn un_nulo_en_un_agrupador_baja_el_servidor_a_cinco() {
        let revisados: BTreeSet<String> = ["Compañía", "Agrupador Nivel 2"].iter().map(|n| n.to_string()).collect();
        let bien = vec![campo("Compañía", Some("Plasencia")), campo("Agrupador Nivel 2", Some("Efectivo"))];
        assert_eq!(nulos(&bien, &revisados, &dms()).calificacion, 10.0);
        let mal = vec![campo("Compañía", Some("Plasencia")), campo("Agrupador Nivel 2", Some("*NA"))];
        let veredicto = nulos(&mal, &revisados, &dms());
        assert_eq!(veredicto.calificacion, 5.0);
        assert!(veredicto.dms[0].servidores[0].nota.contains("Agrupador Nivel 2"));
    }

    #[test]
    fn el_na_sin_asterisco_no_es_de_este_criterio() {
        let revisados: BTreeSet<String> = ["Reporte"].iter().map(|n| n.to_string()).collect();
        assert_eq!(nulos(&[campo("Reporte", Some("NA"))], &revisados, &dms()).calificacion, 10.0);
    }
}
