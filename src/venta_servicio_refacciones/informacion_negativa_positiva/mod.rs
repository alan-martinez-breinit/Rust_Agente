//! Criterio de información negativa o positiva del cubo «Venta Servicio y Refacciones».
//!
//! Sobre el indicador Venta ($), agrupado por compañía y tipo de movimiento: el porcentaje de cancelación no debe ser
//! mayor al 10 % del total de venta. Por compañía, el total es la suma de todos sus movimientos y las cancelaciones son
//! la suma de sus movimientos «CANCELACION» (vienen negativas). El porcentaje es |cancelaciones| ÷ total × 100, con tope
//! de 100 %.
//!
//! Calificación todo o nada por servidor: 10 si todas sus compañías cumplen; 5 si alguna no. El DMS promedia a sus
//! servidores y el cubo a sus DMS. El cálculo es el de Venta Autos (`crate::venta_autos::informacion_negativa_positiva`);
//! aquí cambian la lectura (venta, cubo de Servicio), el texto de la regla y la nota, que habla de pesos.

pub mod datos;

use std::collections::BTreeMap;

use crate::venta_autos::informacion_negativa_positiva::{CompaniaEvaluada, FilaDeMovimiento, Veredicto, negativa_o_positiva as negativa_de_venta};

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Sobre el indicador Venta por compañía y tipo de movimiento: las cancelaciones no deben ser mayores al 10 % del total de venta. Por compañía, el porcentaje es cancelaciones ÷ total de venta (todos los movimientos). El servidor vale 10 si todas sus compañías cumplen y 5 si alguna no. El DMS y el cubo promedian.";

/// Califica información negativa o positiva de Venta Servicio por servidor, DMS y cubo.
pub fn negativa_o_positiva(filas: &[FilaDeMovimiento], dms_de: &BTreeMap<String, String>) -> Veredicto {
    let mut veredicto = negativa_de_venta(filas, dms_de);
    let total: usize = veredicto.dms.iter().flat_map(|d| d.servidores.iter()).map(|s| s.companias.len()).sum();
    let que_fallan: usize = veredicto
        .dms
        .iter()
        .flat_map(|d| d.servidores.iter())
        .flat_map(|s| s.companias.iter())
        .filter(|c| !c.cumple)
        .count();
    veredicto.motivo = if total == 0 {
        "Sin compañías con venta en el periodo.".to_string()
    } else {
        format!("{que_fallan} de {total} compañías tienen más de 10 % de cancelación sobre su venta total.")
    };
    for dms in veredicto.dms.iter_mut() {
        for servidor in dms.servidores.iter_mut() {
            servidor.nota = nota_del_servidor(&servidor.servidor, servidor.calificacion, &servidor.companias);
        }
    }
    veredicto
}

/// Nota del servidor: qué compañías pasan del 10 %, con su porcentaje y sus cifras en pesos.
fn nota_del_servidor(servidor: &str, calificacion: f64, companias: &[CompaniaEvaluada]) -> String {
    let fallan: Vec<&CompaniaEvaluada> = companias.iter().filter(|c| !c.cumple).collect();
    if fallan.is_empty() {
        return format!("El servidor {servidor} sacó {calificacion}: ninguna compañía pasa del 10 % de cancelación sobre su venta total.");
    }
    let detalle = fallan
        .iter()
        .map(|c| {
            format!(
                "{} ({:.1} %: cancelaciones {} de una venta total de {})",
                c.compania,
                c.porcentaje_cancelacion,
                pesos(c.unidades_canceladas),
                pesos(c.unidades_netas)
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "El servidor {servidor} sacó {calificacion} porque {} compañía(s) pasan del 10 % de cancelación sobre su venta total: {detalle}.",
        fallan.len()
    )
}

/// Pesos con separador de miles: 1234567 → «$1,234,567».
fn pesos(valor: f64) -> String {
    let entero = valor.abs().round() as i64;
    let digitos: Vec<char> = entero.to_string().chars().collect();
    let mut con_comas: Vec<char> = Vec::new();
    for (indice, digito) in digitos.iter().rev().enumerate() {
        if indice > 0 && indice % 3 == 0 {
            con_comas.push(',');
        }
        con_comas.push(*digito);
    }
    let numero: String = con_comas.into_iter().rev().collect();
    if valor < 0.0 { format!("-${numero}") } else { format!("${numero}") }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, compania: &str, tipo: &str, venta: f64) -> FilaDeMovimiento {
        FilaDeMovimiento {
            servidor: Some(servidor.to_string()),
            compania: Some(compania.to_string()),
            tipo_de_movimiento: Some(tipo.to_string()),
            unidades: venta,
        }
    }

    #[test]
    fn los_pesos_llevan_separador_de_miles() {
        assert_eq!(pesos(1234567.0), "$1,234,567");
        assert_eq!(pesos(820.4), "$820");
    }

    #[test]
    fn una_compania_con_cancelaciones_bajo_el_diez_por_ciento_vale_diez() {
        let filas = vec![fila("S", "C", "FACTURACION", 100.0), fila("S", "C", "CANCELACION", -5.0)];
        let dms = BTreeMap::from([("S".to_string(), "BPRO".to_string())]);
        let veredicto = negativa_o_positiva(&filas, &dms);
        assert_eq!(veredicto.dms[0].servidores[0].calificacion, 10.0);
    }

    #[test]
    fn una_compania_que_pasa_el_diez_por_ciento_hace_bajar_al_servidor_a_cinco() {
        let filas = vec![fila("S", "D", "FACTURACION", 100.0), fila("S", "D", "CANCELACION", -20.0)];
        let dms = BTreeMap::from([("S".to_string(), "BPRO".to_string())]);
        let veredicto = negativa_o_positiva(&filas, &dms);
        let servidor = &veredicto.dms[0].servidores[0];
        assert_eq!(servidor.calificacion, 5.0);
        assert!(servidor.nota.contains("sacó 5 porque 1 compañía(s)"), "nota: {}", servidor.nota);
    }
}
