//! Consideraciones del modelo del cubo «Finanzas» (skill `Finanzas/7-consideraciones-de-modelo`). No son criterios de
//! calificación del usuario sino consideraciones del cubo; salen en el JSON con los nombres que usa el frontend:
//!
//! - **Cuentas por mapear** (7.1 y 7.4, que piden lo mismo): no debe haber cuentas contables con saldo y Reporte «NA».
//!   Califica 10 × (1 − cuentas sin mapear / cuentas con saldo), redondeada al entero más cercano.
//! - **Balanceo de finanzas** (7.2): por compañía, la suma del Saldo Final del Balance General del mes debe quedar entre
//!   −10 y 10 (sin incluirlos); lo excelente es 0. Cada compañía vale 1 si está en 0 (tolerancia de 0.5), 0.9 si está dentro
//!   del rango sin ser 0 y 0 si queda fuera; el servidor califica 10 × el promedio de sus compañías.
//! - **Saldo mensual final** (7.3): a nivel compañía y rubro, el Saldo Mensual Acumulado (el Saldo Inicial con el que abre
//!   el primer mes del año (en el cubo) más los Saldos Mensuales hasta el mes revisado) debe ser igual al Saldo Final del mes.
//!   Resta 0 (tolerancia de 0.5) es «check»; con diferencia, «tacha». Califica 10 × (combinaciones en check / revisadas).
//!   Sumar el Saldo Inicial es una interpretación: sin él, todas las cuentas de balance (que arrastran saldo del año
//!   anterior) saldrían con diferencia aunque el cubo estuviera bien.
//!
//! Las fórmulas son las de la skill (examen con crédito parcial), no el todo o nada de los otros criterios. Cada servidor
//! se califica con sus filas del mes más reciente que tenga datos; el DMS promedia a sus servidores y el cubo a sus DMS.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use reqwest::Client;

use crate::artus::INDICADOR_DE_FINANZAS;
use crate::backend::normalizar;
use crate::finanzas::{FilaDeSaldos, Resultado, ResultadoDeServidor, armar, dinero, limitar, por_servidor, redondear};

pub const REGLA_DE_CUENTAS: &str = "No debe haber cuentas contables con saldo y Reporte NA (ni 7.1 ni 7.4). Por servidor: 10 × (1 − cuentas sin mapear / cuentas con saldo), redondeada al entero más cercano; el DMS y el cubo promedian.";
pub const REGLA_DE_BALANCEO: &str = "Por compañía, el saldo final del Balance General del mes debe estar entre −10 y 10 (sin incluirlos); lo excelente es 0. Cada compañía vale 1 en 0 (±0.5), 0.9 dentro del rango y 0 fuera; el servidor califica 10 × el promedio de sus compañías.";
pub const REGLA_DE_SALDO_MENSUAL: &str = "A nivel compañía y rubro, el Saldo Mensual Acumulado (saldo inicial del primer mes del año + saldos mensuales hasta el mes revisado) debe ser igual al Saldo Final del mes: resta 0 (±0.5) es check, con diferencia es tacha. Por servidor: 10 × (combinaciones en check / revisadas), redondeada al entero más cercano.";

/// Un saldo de hasta este valor (en pesos) cuenta como 0.
const TOLERANCIA: f64 = 0.5;
/// Los saldos de las compañías se aceptan si quedan estrictamente entre −RANGO y RANGO.
const RANGO_DEL_BALANCE: f64 = 10.0;
const MAXIMO_DE_LINEAS: usize = 5;

/// Una cuenta contable con saldo en el mes y su Reporte.
#[derive(Debug, Clone)]
pub struct FilaDeCuenta {
    pub servidor: String,
    pub cuenta: Option<String>,
    pub reporte: Option<String>,
}

/// Lee las cuentas contables con saldo final distinto de 0 en el periodo, con su Reporte. Devuelve también si la lectura
/// quedó completa.
#[allow(clippy::too_many_arguments)]
pub async fn leer_cuentas(
    http: &Client,
    direccion_api: &str,
    token: &str,
    clave_del_cubo: i64,
    dimension_de_servidor: &str,
    desde: NaiveDate,
    hasta: NaiveDate,
) -> Result<(Vec<FilaDeCuenta>, bool), String> {
    let lectura = crate::lectura::leer_completa_con_indicador(
        http,
        direccion_api,
        token,
        clave_del_cubo,
        INDICADOR_DE_FINANZAS,
        &[dimension_de_servidor, "cuenta-contable", "reporte"],
        desde,
        hasta,
    )
    .await?;
    let completa = lectura.completa;
    let filas = lectura
        .filas
        .into_iter()
        .filter(|fila| fila.unidades.abs() > 0.005)
        .map(|fila| FilaDeCuenta {
            servidor: fila.valores.first().cloned().flatten().unwrap_or_else(|| "(sin servidor)".to_string()),
            cuenta: fila.valores.get(1).cloned().flatten(),
            reporte: fila.valores.get(2).cloned().flatten(),
        })
        .collect();
    Ok((filas, completa))
}

/// `true` si el Reporte es nulo, vacío, «NA», «*NA» o «NULL»: la cuenta no está mapeada.
fn sin_reporte(reporte: Option<&str>) -> bool {
    let Some(texto) = reporte else {
        return true;
    };
    matches!(normalizar(texto).as_str(), "" | "NA" | "NULL")
}

/// Califica «Cuentas por mapear» por servidor, DMS y cubo.
pub fn cuentas_por_mapear(filas: &[FilaDeCuenta], dms_de: &BTreeMap<String, String>) -> Resultado {
    let mut por_servidor: BTreeMap<&str, Vec<&FilaDeCuenta>> = BTreeMap::new();
    for fila in filas {
        por_servidor.entry(fila.servidor.as_str()).or_default().push(fila);
    }
    let mut servidores = Vec::new();
    for (servidor, del_servidor) in por_servidor {
        let mut con_saldo: BTreeSet<String> = BTreeSet::new();
        let mut sin_mapear: BTreeSet<String> = BTreeSet::new();
        for fila in del_servidor {
            let cuenta = fila.cuenta.clone().unwrap_or_else(|| "(sin cuenta)".to_string());
            if sin_reporte(fila.reporte.as_deref()) {
                sin_mapear.insert(cuenta.clone());
            }
            con_saldo.insert(cuenta);
        }
        let total = con_saldo.len();
        if total == 0 {
            continue;
        }
        let nota_cruda = 10.0 * (1.0 - sin_mapear.len() as f64 / total as f64);
        let calificacion = redondear(nota_cruda);
        let nota = if sin_mapear.is_empty() {
            format!("{total} cuentas con saldo y ninguna con Reporte NA: 10.")
        } else {
            let nombres: Vec<String> = sin_mapear.iter().cloned().collect();
            format!(
                "{} cuentas con saldo y Reporte NA de {total}: 10 × (1 − {}/{total}) = {nota_cruda:.1}, calificación {calificacion:.0}. Sin mapear: {}.",
                sin_mapear.len(),
                sin_mapear.len(),
                limitar(&nombres, MAXIMO_DE_LINEAS)
            )
        };
        servidores.push(ResultadoDeServidor {
            servidor: servidor.to_string(),
            calificacion,
            nota,
            revisados: total as i64,
        });
    }
    let con_falla = servidores.iter().filter(|s| s.calificacion < 10.0).count();
    let resumen = format!("{con_falla} de {} servidores con cuentas con saldo y Reporte NA.", servidores.len());
    armar(servidores, dms_de, "Sin cuentas con saldo en el mes: no hay nada que revisar.", &resumen)
}

/// `true` si el Reporte es el del Balance General («Balance General», «BG Nissan», «Balance Consolidado»…).
fn es_balance(reporte: Option<&str>) -> bool {
    reporte.map(normalizar).is_some_and(|nombre| nombre.starts_with("BALANCE") || nombre.starts_with("BG"))
}

/// Califica «Balanceo de finanzas» por servidor, DMS y cubo.
pub fn balanceo(filas: &[FilaDeSaldos], dms_de: &BTreeMap<String, String>) -> Resultado {
    let mut servidores = Vec::new();
    for (servidor, (mes, del_servidor)) in por_servidor(filas) {
        let mut saldos: BTreeMap<String, f64> = BTreeMap::new();
        for fila in del_servidor.iter().filter(|fila| fila.mes == mes && es_balance(fila.reporte.as_deref())) {
            let compania = fila.compania.clone().unwrap_or_else(|| "(sin compañía)".to_string());
            *saldos.entry(compania).or_insert(0.0) += fila.final_del_mes;
        }
        if saldos.is_empty() {
            continue;
        }
        let mut puntos = Vec::new();
        let mut fuera: Vec<String> = Vec::new();
        let mut distintas_de_cero = 0usize;
        for (compania, saldo) in &saldos {
            if saldo.abs() <= TOLERANCIA {
                puntos.push(1.0);
            } else if saldo.abs() < RANGO_DEL_BALANCE {
                puntos.push(0.9);
                distintas_de_cero += 1;
            } else {
                puntos.push(0.0);
                fuera.push(format!("{compania} con saldo final {}, fuera del rango (−10 a 10)", dinero(*saldo)));
            }
        }
        let promedio_de_companias = puntos.iter().sum::<f64>() / puntos.len() as f64;
        let calificacion = redondear(10.0 * promedio_de_companias);
        let total = saldos.len();
        let nota = if fuera.is_empty() {
            format!(
                "Mes {mes}: las {total} compañías del Balance General quedan dentro del rango (−10 a 10); {distintas_de_cero} sin ser exactamente 0: calificación {calificacion:.0}."
            )
        } else {
            format!(
                "Mes {mes}: {} de {total} compañías fuera del rango (−10 a 10): {}. Calificación {calificacion:.0}.",
                fuera.len(),
                limitar(&fuera, MAXIMO_DE_LINEAS)
            )
        };
        servidores.push(ResultadoDeServidor {
            servidor: servidor.to_string(),
            calificacion,
            nota,
            revisados: total as i64,
        });
    }
    let con_falla = servidores.iter().filter(|s| s.calificacion < 10.0).count();
    let resumen = format!("{con_falla} de {} servidores con compañías que no cuadran en 0.", servidores.len());
    armar(servidores, dms_de, "Sin filas del Balance General en el cubo: no se puede revisar el balanceo.", &resumen)
}

/// Califica «Saldo mensual final» por servidor, DMS y cubo.
pub fn saldo_mensual_final(filas: &[FilaDeSaldos], dms_de: &BTreeMap<String, String>) -> Resultado {
    let mut servidores = Vec::new();
    for (servidor, (mes, del_servidor)) in por_servidor(filas) {
        // (compañía, rubro) -> mes -> (inicial, mensual, final), sumando los reportes.
        let mut combinaciones: BTreeMap<(String, String), BTreeMap<&str, [f64; 3]>> = BTreeMap::new();
        let anio = mes.get(..4).unwrap_or_default();
        for fila in del_servidor.iter().filter(|fila| fila.mes.as_str() <= mes.as_str() && fila.mes.get(..4) == Some(anio)) {
            let compania = fila.compania.clone().unwrap_or_else(|| "(sin compañía)".to_string());
            let rubro = fila.rubro.clone().unwrap_or_else(|| "(sin rubro)".to_string());
            let meses = combinaciones.entry((compania, rubro)).or_default().entry(fila.mes.as_str()).or_insert([0.0; 3]);
            meses[0] += fila.inicial;
            meses[1] += fila.mensual;
            meses[2] += fila.final_del_mes;
        }
        let mut revisadas = 0i64;
        let mut en_check = 0i64;
        let mut tachas: Vec<String> = Vec::new();
        for ((compania, rubro), meses) in &combinaciones {
            let Some(final_del_mes) = meses.get(mes.as_str()).map(|saldos| saldos[2]) else {
                continue;
            };
            let inicial_del_primer_mes = meses.values().next().map(|saldos| saldos[0]).unwrap_or(0.0);
            let acumulado = inicial_del_primer_mes + meses.values().map(|saldos| saldos[1]).sum::<f64>();
            let diferencia = final_del_mes - acumulado;
            revisadas += 1;
            if diferencia.abs() <= TOLERANCIA {
                en_check += 1;
            } else {
                tachas.push(format!(
                    "{compania} / {rubro}: saldo mensual acumulado {}, saldo final {}, diferencia {}",
                    dinero(acumulado),
                    dinero(final_del_mes),
                    dinero(diferencia)
                ));
            }
        }
        if revisadas == 0 {
            continue;
        }
        let nota_cruda = 10.0 * en_check as f64 / revisadas as f64;
        let calificacion = redondear(nota_cruda);
        let nota = if tachas.is_empty() {
            format!("Mes {mes}: las {revisadas} combinaciones compañía/rubro tienen saldo mensual acumulado igual al saldo final: 10.")
        } else {
            format!(
                "Mes {mes}: {} de {revisadas} combinaciones compañía/rubro con diferencia: 10 × ({en_check}/{revisadas}) = {nota_cruda:.1}, calificación {calificacion:.0}. {}.",
                tachas.len(),
                limitar(&tachas, MAXIMO_DE_LINEAS)
            )
        };
        servidores.push(ResultadoDeServidor { servidor: servidor.to_string(), calificacion, nota, revisados: revisadas });
    }
    let con_falla = servidores.iter().filter(|s| s.calificacion < 10.0).count();
    let resumen = format!("{con_falla} de {} servidores con diferencias entre saldo mensual acumulado y saldo final.", servidores.len());
    armar(servidores, dms_de, "Sin filas de compañía y rubro en el cubo: no se puede revisar el saldo mensual.", &resumen)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("S1".to_string(), "BPRO".to_string())])
    }

    fn cuenta(cuenta: &str, reporte: Option<&str>) -> FilaDeCuenta {
        FilaDeCuenta { servidor: "S1".to_string(), cuenta: Some(cuenta.to_string()), reporte: reporte.map(str::to_string) }
    }

    fn saldo(compania: &str, reporte: &str, rubro: &str, mes: &str, inicial: f64, mensual: f64, final_del_mes: f64) -> FilaDeSaldos {
        FilaDeSaldos {
            servidor: "S1".to_string(),
            compania: Some(compania.to_string()),
            reporte: Some(reporte.to_string()),
            rubro: Some(rubro.to_string()),
            mes: mes.to_string(),
            inicial,
            mensual,
            final_del_mes,
        }
    }

    #[test]
    fn las_cuentas_sin_reporte_son_las_sin_mapear() {
        assert!(sin_reporte(None));
        assert!(sin_reporte(Some("NA")));
        assert!(sin_reporte(Some("*NA")));
        assert!(sin_reporte(Some(" ")));
        assert!(!sin_reporte(Some("Balance General")));
    }

    #[test]
    fn cuentas_por_mapear_califica_con_la_formula_de_la_skill() {
        // 1 de 4 cuentas sin mapear: 10 × (1 − 1/4) = 7.5 => 8.
        let filas = vec![
            cuenta("1001", Some("Balance General")),
            cuenta("1002", Some("Balance General")),
            cuenta("5001", Some("Estado de Resultados")),
            cuenta("9999", Some("NA")),
        ];
        let resultado = cuentas_por_mapear(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(8.0));
        let nota = &resultado.dms[0].servidores[0].nota;
        assert!(nota.contains("1 cuentas con saldo y Reporte NA de 4") && nota.contains("9999"), "{nota}");
    }

    #[test]
    fn sin_cuentas_sin_mapear_vale_diez() {
        let filas = vec![cuenta("1001", Some("Balance General")), cuenta("1002", Some("Estado de Resultados"))];
        assert_eq!(cuentas_por_mapear(&filas, &dms()).calificacion, Some(10.0));
    }

    #[test]
    fn el_balanceo_da_un_punto_en_cero_nueve_decimas_en_rango_y_nada_fuera() {
        let filas = vec![
            // Compañía A: 100 − 99.8 = 0.2 => en 0.
            saldo("A", "Balance General", "Activo", "2026/12", 0.0, 0.0, 100.0),
            saldo("A", "Balance General", "Pasivo", "2026/12", 0.0, 0.0, -99.8),
            // Compañía B: 5 => dentro del rango.
            saldo("B", "BALANCE GENERAL", "Activo", "2026/12", 0.0, 0.0, 5.0),
            // Compañía C: −943 => fuera.
            saldo("C", "Balance General", "Activo", "2026/12", 0.0, 0.0, -943.0),
            // Un Estado de Resultados no cuenta.
            saldo("C", "Estado de Resultados", "Ventas", "2026/12", 0.0, 0.0, 5000.0),
        ];
        // (1 + 0.9 + 0) / 3 = 0.633 => 6.33 => 6.
        let resultado = balanceo(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(6.0));
        let nota = &resultado.dms[0].servidores[0].nota;
        assert!(nota.contains("1 de 3 compañías fuera del rango") && nota.contains("C con saldo final -943.00"), "{nota}");
    }

    #[test]
    fn el_balanceo_sin_balance_general_no_tiene_nota() {
        let filas = vec![saldo("A", "Estado de Resultados", "Ventas", "2026/12", 0.0, 1.0, 1.0)];
        assert_eq!(balanceo(&filas, &dms()).calificacion, None);
    }

    #[test]
    fn el_saldo_mensual_acumulado_suma_el_inicial_del_primer_mes() {
        let filas = vec![
            // Balance: abre en 100, +10 y +5 => 115 en el segundo mes.
            saldo("A", "Balance General", "Activo Circulante", "2026/01", 100.0, 10.0, 110.0),
            saldo("A", "Balance General", "Activo Circulante", "2026/02", 110.0, 5.0, 115.0),
            // Resultados: abre en 0, −20 y −30 => −50.
            saldo("A", "Estado de Resultados", "Costos", "2026/01", 0.0, -20.0, -20.0),
            saldo("A", "Estado de Resultados", "Costos", "2026/02", -20.0, -30.0, -50.0),
        ];
        let resultado = saldo_mensual_final(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(10.0));
    }

    #[test]
    fn una_diferencia_entre_acumulado_y_final_se_tacha_y_baja_la_nota() {
        let filas = vec![
            saldo("A", "Estado de Resultados", "Costos", "2026/01", 0.0, -20.0, -20.0),
            // El saldo final de febrero no cuadra: −50 de acumulado contra −47.28.
            saldo("A", "Estado de Resultados", "Costos", "2026/02", -20.0, -30.0, -47.28),
            saldo("A", "Estado de Resultados", "Ventas", "2026/01", 0.0, 40.0, 40.0),
            saldo("A", "Estado de Resultados", "Ventas", "2026/02", 40.0, 10.0, 50.0),
        ];
        // 1 de 2 en check => 5.
        let resultado = saldo_mensual_final(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(5.0));
        let nota = &resultado.dms[0].servidores[0].nota;
        assert!(nota.contains("A / Costos: saldo mensual acumulado -50.00, saldo final -47.28, diferencia 2.72"), "{nota}");
    }

    #[test]
    fn el_saldo_mensual_revisa_el_mes_mas_reciente_del_servidor() {
        // Diciembre sin diferencia; noviembre sí la tenía, pero ya no se revisa.
        let filas = vec![
            saldo("A", "Estado de Resultados", "Ventas", "2026/11", 0.0, 10.0, 99.0),
            saldo("A", "Estado de Resultados", "Ventas", "2026/12", 99.0, 1.0, 11.0 + 0.0),
        ];
        // acumulado a diciembre = 0 + 10 + 1 = 11 y final = 11.
        let resultado = saldo_mensual_final(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(10.0));
        assert!(resultado.dms[0].servidores[0].nota.contains("Mes 2026/12"));
    }
}
