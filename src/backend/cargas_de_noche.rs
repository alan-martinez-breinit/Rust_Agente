//! «Cargas de noche» del backend DCA (`GET /api/etl/monitor/night-loads`): a qué hora ejecuta cada servidor.
//!
//! El backend devuelve una fila por cuenta, DMS, servidor y tramo: «antes de medianoche» son las ejecuciones que
//! empiezan de 8:00 p. m. a 11:59 p. m. y «después de medianoche» las demás. Un servidor puede salir en los dos
//! tramos; aquí cuenta **el tramo con más ejecuciones** (en un empate, «después de medianoche»).
//!
//! Esta parte es pura: no hace red, solo lee y decide con lo que el backend ya respondió.

use std::collections::BTreeMap;

use serde_json::Value;

use super::normalizar;

/// El tramo de la noche en que se programa un servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TramoDeCarga {
    AntesDeMedianoche,
    DespuesDeMedianoche,
}

/// Una fila de «Cargas de noche»: un servidor de una cuenta y un DMS en uno de los dos tramos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargaDeNoche {
    pub cuenta: String,
    pub dms: String,
    pub servidor: String,
    pub antes_de_medianoche: bool,
    pub ejecuciones: u64,
}

/// La programación de un servidor: el tramo que cuenta y las ejecuciones que sumó en cada uno.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgramacionDeCarga {
    pub tramo: TramoDeCarga,
    pub ejecuciones_antes: u64,
    pub ejecuciones_despues: u64,
}

/// Lee la respuesta de `night-loads` (`{ "evening_from_hour": 20, "rows": [ ... ] }`). Una fila sin servidor o con
/// campos que no son los esperados se ignora.
pub fn cargas_desde_json(carga: &Value) -> Vec<CargaDeNoche> {
    carga
        .get("rows")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|fila| {
            let texto = |campo: &str| fila.get(campo).and_then(Value::as_str).map(|t| t.trim().to_string());
            let servidor = texto("server").filter(|t| !t.is_empty())?;
            Some(CargaDeNoche {
                cuenta: texto("account").unwrap_or_default(),
                dms: texto("dms").unwrap_or_default(),
                servidor,
                antes_de_medianoche: fila.get("before_midnight").and_then(Value::as_bool)?,
                ejecuciones: fila.get("executions").and_then(Value::as_u64).unwrap_or(0),
            })
        })
        .collect()
}

/// La programación de los `servidores` (nombres como los trae Artus) en la `cuenta` del backend. Los nombres se
/// comparan sin mayúsculas, acentos ni signos. Un servidor sin filas en «Cargas de noche» no aparece en el mapa.
pub fn programacion_de_los_servidores<'a>(
    cargas: &[CargaDeNoche],
    cuenta: &str,
    servidores: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, ProgramacionDeCarga> {
    let cuenta = normalizar(cuenta);
    // servidor normalizado -> (ejecuciones antes, ejecuciones después), sumadas entre DMS.
    let mut sumas: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for carga in cargas.iter().filter(|c| normalizar(&c.cuenta) == cuenta) {
        let suma = sumas.entry(normalizar(&carga.servidor)).or_default();
        if carga.antes_de_medianoche {
            suma.0 += carga.ejecuciones;
        } else {
            suma.1 += carga.ejecuciones;
        }
    }
    servidores
        .into_iter()
        .filter_map(|servidor| {
            let (antes, despues) = *sumas.get(&normalizar(servidor))?;
            let tramo = if antes > despues { TramoDeCarga::AntesDeMedianoche } else { TramoDeCarga::DespuesDeMedianoche };
            Some((
                servidor.to_string(),
                ProgramacionDeCarga { tramo, ejecuciones_antes: antes, ejecuciones_despues: despues },
            ))
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use serde_json::json;

    use super::*;

    fn carga(cuenta: &str, servidor: &str, antes: bool, ejecuciones: u64) -> CargaDeNoche {
        CargaDeNoche {
            cuenta: cuenta.into(),
            dms: "BPRO".into(),
            servidor: servidor.into(),
            antes_de_medianoche: antes,
            ejecuciones,
        }
    }

    #[test]
    fn lee_la_respuesta_del_backend_e_ignora_filas_incompletas() {
        let respuesta = json!({
            "evening_from_hour": 20,
            "rows": [
                { "account": "Acasa", "dms": "BPRO", "server": "Baic Metepec", "before_midnight": true, "hours": [21], "executions": 7 },
                { "account": "Acasa", "dms": "BPRO", "server": "  ", "before_midnight": true, "hours": [21], "executions": 1 },
                { "account": "Acasa", "dms": "BPRO", "server": "Sin tramo", "hours": [4], "executions": 1 }
            ]
        });
        let cargas = cargas_desde_json(&respuesta);
        assert_eq!(cargas, vec![carga("Acasa", "Baic Metepec", true, 7)]);
        assert!(cargas_desde_json(&json!({})).is_empty());
    }

    #[test]
    fn el_tramo_con_mas_ejecuciones_es_el_que_cuenta() {
        // El caso de «Cargas de noche»: 7 ejecuciones antes de medianoche y 1,223 después.
        let cargas = vec![
            carga("Acasa", "Baic Metepec", true, 7),
            carga("Acasa", "Baic Metepec", false, 1223),
            carga("Acasa", "Mazda Metepec", true, 31),
        ];
        let mapa = programacion_de_los_servidores(&cargas, "Acasa", ["Baic Metepec", "Mazda Metepec"]);
        assert_eq!(
            mapa["Baic Metepec"],
            ProgramacionDeCarga { tramo: TramoDeCarga::DespuesDeMedianoche, ejecuciones_antes: 7, ejecuciones_despues: 1223 }
        );
        assert_eq!(mapa["Mazda Metepec"].tramo, TramoDeCarga::AntesDeMedianoche);
    }

    #[test]
    fn un_empate_cuenta_como_despues_de_medianoche() {
        let cargas = vec![carga("Acasa", "A", true, 5), carga("Acasa", "A", false, 5)];
        let mapa = programacion_de_los_servidores(&cargas, "Acasa", ["A"]);
        assert_eq!(mapa["A"].tramo, TramoDeCarga::DespuesDeMedianoche);
    }

    #[test]
    fn solo_cuenta_la_cuenta_pedida_y_compara_sin_mayusculas_ni_espacios() {
        let cargas = vec![
            carga("Acasa", "BMW  Interlomas", true, 10),
            carga("Otra", "BMW Interlomas", false, 99),
            carga("Acasa", "bmw interlomas", true, 2),
        ];
        let mapa = programacion_de_los_servidores(&cargas, "ACASA", ["BMW Interlomas"]);
        assert_eq!(mapa["BMW Interlomas"].ejecuciones_antes, 12);
        assert_eq!(mapa["BMW Interlomas"].ejecuciones_despues, 0);
    }

    #[test]
    fn un_servidor_sin_filas_no_aparece() {
        let cargas = vec![carga("Acasa", "A", true, 5)];
        let mapa = programacion_de_los_servidores(&cargas, "Acasa", ["A", "B"]);
        assert!(mapa.contains_key("A"));
        assert!(!mapa.contains_key("B"));
    }
}
