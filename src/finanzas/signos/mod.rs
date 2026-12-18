//! Criterio «Información negativa o positiva» del cubo «Finanzas» (skill `Finanzas/3-informacion-negativa-o-positiva`,
//! tipo saldos): los saldos deben concordar con su signo.
//!
//! El cubo guarda los saldos con signo contable: Activo, Ventas y Utilidades en positivo; Pasivo, Capital, Costos y Gastos
//! en negativo. Para cada compañía y rubro del mes más reciente se suma el Saldo Final (de todos los reportes) y se
//! compara con el signo que le toca a su naturaleza. Un saldo en 0 (±0.5) concuerda con cualquier signo.
//!
//! La skill dice que el usuario daría la lista de signos por rubro y todavía no la hay, así que este criterio usa solo los
//! rubros cuya naturaleza se reconoce por su nombre (ver [`signo_esperado`]) y anota los demás sin contarlos:
//! - Positivo: Activo… (Activo Circulante, Diferido, Fijo…), Otros Activos y Ventas… (Ventas, Ventas Netas).
//! - Negativo: Pasivo…, Capital… (Capital Contable, Capital Social), Costo(s)… y Gastos… .
//! - Sin signo definido (no cuentan): las cuentas complementarias o de depreciación, las utilidades, EBITDA, otros
//!   productos y gastos, costos y gastos financieros… y cualquier rubro con otro nombre.
//!
//! Calificación como en los demás criterios del proyecto, todo o nada por servidor: 10 si todos sus rubros revisados
//! concuerdan con su signo y 5 si alguno no. El DMS promedia a sus servidores y el cubo a sus DMS. Un servidor sin ningún
//! rubro revisable queda sin nota.

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::normalizar;
use crate::finanzas::{FilaDeSaldos, Resultado, ResultadoDeServidor, armar, dinero, limitar, por_servidor};

pub const CALIFICACION_OK: f64 = 10.0;
pub const CALIFICACION_MAL: f64 = 5.0;
/// Un saldo de hasta este valor (en pesos) cuenta como 0.
const TOLERANCIA: f64 = 0.5;

/// La regla del criterio, en una frase (va en el criterio del JSON).
pub const REGLA_TEXTO: &str = "Por compañía y rubro del mes más reciente, el Saldo Final debe concordar con su signo: Activo y Ventas en positivo; Pasivo, Capital, Costos y Gastos en negativo (un saldo en 0 concuerda). Los rubros sin signo definido no cuentan y se anotan. El servidor vale 10 si todos sus rubros concuerdan y 5 si alguno no; el DMS y el cubo promedian.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signo {
    Positivo,
    Negativo,
}

impl Signo {
    fn texto(self) -> &'static str {
        match self {
            Signo::Positivo => "positivo",
            Signo::Negativo => "negativo",
        }
    }
}

/// El signo que debe tener el saldo de un rubro por su nombre, o `None` si no se puede saber con certeza.
pub fn signo_esperado(rubro: &str) -> Option<Signo> {
    let nombre = normalizar(rubro);
    // Cuentas complementarias (depreciación acumulada…) y los rubros mixtos (financieros, productos) no tienen signo único.
    if ["COMPLEMENT", "DEPRECIACION", "ACUMULAD", "PRODUCTO", "FINANC", "INTEGRAL"].iter().any(|parte| nombre.contains(parte)) {
        return None;
    }
    if nombre.starts_with("ACTIVO") || nombre == "OTROSACTIVOS" || nombre.starts_with("VENTA") {
        Some(Signo::Positivo)
    } else if nombre.starts_with("PASIVO")
        || nombre.starts_with("CAPITAL")
        || nombre.starts_with("COSTO")
        || nombre.starts_with("GASTO")
    {
        Some(Signo::Negativo)
    } else {
        None
    }
}

fn concuerda(saldo: f64, signo: Signo) -> bool {
    if saldo.abs() <= TOLERANCIA {
        return true;
    }
    match signo {
        Signo::Positivo => saldo > 0.0,
        Signo::Negativo => saldo < 0.0,
    }
}

/// Califica el criterio por servidor, DMS y cubo.
pub fn informacion_negativa_positiva(filas: &[FilaDeSaldos], dms_de: &BTreeMap<String, String>) -> Resultado {
    let mut servidores = Vec::new();
    for (servidor, (mes, del_servidor)) in por_servidor(filas) {
        // Saldo final por (compañía, rubro) del mes, sumando los reportes.
        let mut saldos: BTreeMap<(String, String), f64> = BTreeMap::new();
        for fila in del_servidor.iter().filter(|fila| fila.mes == mes) {
            let compania = fila.compania.clone().unwrap_or_else(|| "(sin compañía)".to_string());
            let rubro = fila.rubro.clone().unwrap_or_else(|| "(sin rubro)".to_string());
            *saldos.entry((compania, rubro)).or_insert(0.0) += fila.final_del_mes;
        }
        let mut revisados = 0i64;
        let mut fallas: Vec<String> = Vec::new();
        let mut sin_signo: BTreeSet<String> = BTreeSet::new();
        for ((compania, rubro), saldo) in &saldos {
            let Some(signo) = signo_esperado(rubro) else {
                sin_signo.insert(rubro.clone());
                continue;
            };
            revisados += 1;
            if !concuerda(*saldo, signo) {
                fallas.push(format!("{compania} / {rubro}: {} (debía ser {})", dinero(*saldo), signo.texto()));
            }
        }
        if revisados == 0 {
            continue;
        }
        let anexo = if sin_signo.is_empty() {
            String::new()
        } else {
            let nombres: Vec<String> = sin_signo.into_iter().collect();
            format!(" Sin signo definido (no cuentan): {}.", limitar(&nombres, 6))
        };
        let (calificacion, nota) = if fallas.is_empty() {
            (
                CALIFICACION_OK,
                format!("Mes {mes}: los {revisados} rubros por compañía revisados concuerdan con su signo.{anexo}"),
            )
        } else {
            (
                CALIFICACION_MAL,
                format!(
                    "Mes {mes}: {} de {revisados} rubros por compañía no concuerdan con su signo: {}.{anexo}",
                    fallas.len(),
                    limitar(&fallas, 5)
                ),
            )
        };
        servidores.push(ResultadoDeServidor { servidor: servidor.to_string(), calificacion, nota, revisados });
    }
    let con_falla = servidores.iter().filter(|s| s.calificacion < CALIFICACION_OK).count();
    let resumen = format!("{con_falla} de {} servidores con saldos de signo contrario.", servidores.len());
    armar(servidores, dms_de, "Sin rubros con signo definido que revisar en el cubo.", &resumen)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(servidor: &str, compania: &str, rubro: &str, mes: &str, final_del_mes: f64) -> FilaDeSaldos {
        FilaDeSaldos {
            servidor: servidor.to_string(),
            compania: Some(compania.to_string()),
            reporte: Some("Balance General".to_string()),
            rubro: Some(rubro.to_string()),
            mes: mes.to_string(),
            inicial: 0.0,
            mensual: 0.0,
            final_del_mes,
        }
    }

    fn dms() -> BTreeMap<String, String> {
        BTreeMap::from([("S1".to_string(), "BPRO".to_string())])
    }

    #[test]
    fn el_signo_sale_del_nombre_del_rubro() {
        assert_eq!(signo_esperado("Activo Circulante"), Some(Signo::Positivo));
        assert_eq!(signo_esperado("ACTIVO FIJO"), Some(Signo::Positivo));
        assert_eq!(signo_esperado("Ventas Netas"), Some(Signo::Positivo));
        assert_eq!(signo_esperado("Pasivo a Largo Plazo"), Some(Signo::Negativo));
        assert_eq!(signo_esperado("Capital Contable"), Some(Signo::Negativo));
        assert_eq!(signo_esperado("Costos Netos"), Some(Signo::Negativo));
        assert_eq!(signo_esperado("Gastos Operación"), Some(Signo::Negativo));
        assert_eq!(signo_esperado("Depreciacion Acumulada"), None);
        assert_eq!(signo_esperado("Complementarias De Activo"), None);
        assert_eq!(signo_esperado("Utilidad Neta"), None);
        assert_eq!(signo_esperado("Gastos y Productos Financieros"), None);
        assert_eq!(signo_esperado("Costo Integral de Fin."), None);
    }

    #[test]
    fn todos_los_rubros_con_su_signo_valen_diez() {
        let filas = vec![
            fila("S1", "Comp A", "Activo Circulante", "2026/12", 500.0),
            fila("S1", "Comp A", "Pasivo Circulante", "2026/12", -300.0),
            fila("S1", "Comp A", "Utilidad Neta", "2026/12", -9.0),
        ];
        let resultado = informacion_negativa_positiva(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(10.0));
        assert!(resultado.dms[0].servidores[0].nota.contains("Utilidad Neta"));
    }

    #[test]
    fn un_rubro_con_signo_contrario_baja_el_servidor_a_cinco() {
        let filas = vec![
            fila("S1", "Comp A", "Activo Circulante", "2026/12", -3727294.62),
            fila("S1", "Comp A", "Pasivo Circulante", "2026/12", -300.0),
        ];
        let resultado = informacion_negativa_positiva(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(5.0));
        let nota = &resultado.dms[0].servidores[0].nota;
        assert!(nota.contains("Comp A / Activo Circulante: -3,727,294.62 (debía ser positivo)"), "{nota}");
        assert!(nota.contains("1 de 2"), "{nota}");
    }

    #[test]
    fn un_saldo_en_cero_concuerda_con_cualquier_signo() {
        let filas = vec![fila("S1", "Comp A", "Activo Diferido", "2026/12", 0.2), fila("S1", "Comp A", "Capital", "2026/12", 0.0)];
        assert_eq!(informacion_negativa_positiva(&filas, &dms()).calificacion, Some(10.0));
    }

    #[test]
    fn se_revisa_el_mes_mas_reciente_del_servidor() {
        let filas = vec![
            fila("S1", "Comp A", "Activo Circulante", "2026/11", -50.0),
            fila("S1", "Comp A", "Activo Circulante", "2026/12", 50.0),
        ];
        let resultado = informacion_negativa_positiva(&filas, &dms());
        assert_eq!(resultado.calificacion, Some(10.0));
        assert!(resultado.dms[0].servidores[0].nota.contains("Mes 2026/12"));
    }

    #[test]
    fn los_reportes_del_mismo_rubro_se_suman() {
        let mut otra = fila("S1", "Comp A", "Capital Contable", "2026/12", 120.0);
        otra.reporte = Some("Balance Combinado".to_string());
        let filas = vec![fila("S1", "Comp A", "Capital Contable", "2026/12", -100.0), otra];
        // -100 + 120 = 20: positivo, no concuerda con Capital.
        assert_eq!(informacion_negativa_positiva(&filas, &dms()).calificacion, Some(5.0));
    }

    #[test]
    fn sin_rubros_con_signo_no_hay_nota() {
        let filas = vec![fila("S1", "Comp A", "Utilidad Neta", "2026/12", 5.0)];
        assert_eq!(informacion_negativa_positiva(&filas, &dms()).calificacion, None);
    }
}
