//! Criterio «Información actualizada» del cubo «Inventario Refacciones».
//!
//! Misma regla que Inventario Autos por Fecha Entrada Inventario (`inventario_autos::informacion_actualizada`), pero sobre
//! tres campos de fecha del cubo: Fecha Última Venta, Fecha Última Compra y Fecha Alta Refacción. Para cada campo, la
//! fecha máxima del servidor (con existencia distinta de 0) recibe el mismo escalón: 10 si es el día hábil anterior o
//! después; 9 si cae en los últimos 7 días hábiles; 8 si es del mes en curso; 7 si es del mes anterior; 5 en otro caso.
//! Un campo sin fecha válida vale 5.
//!
//! El servidor vale 10 si al menos uno de sus tres campos llega al día hábil anterior (Venta O Compra O Alta); si
//! ninguno llega (o ninguno tiene fecha válida), vale 5. El DMS promedia a sus servidores
//! con nota y el cubo a sus DMS. Un servidor sin movimientos en el mes en curso no se califica y su nota lo dice.
//!
//! Esta parte es pura: no hace red ni lee archivos, solo califica datos ya obtenidos.

use std::collections::BTreeMap;

use chrono::NaiveDate;

use crate::calendario::{formato_dia, ultimos_dias_habiles};
use crate::inventario_autos::informacion_actualizada::{
    DIAS_HABILES_DE_LA_VENTANA, Escalon, FilaDeInventario, ServidorObservado, SinInformacion, escalon_de_ultima_fecha,
    observar, servidores_sin_informacion,
};

/// Los tres campos de fecha del cubo: (slug, nombre como sale en las notas).
pub const CAMPOS: [(&str, &str); 3] = [
    ("fecha-ult-venta", "Fecha Última Venta"),
    ("fecha-ult-compra", "Fecha Última Compra"),
    ("fecha-alta-refaccion", "Fecha Alta Refacción"),
];

/// Calificación de un campo sin fecha válida, y de un servidor sin ningún campo al día.
pub const CALIFICACION_MALA: f64 = 5.0;

/// Texto de la regla para el archivo de salida.
pub const REGLA_TEXTO: &str = "Por servidor, con existencia distinta de 0 y la fecha máxima de cada campo (Fecha Última Venta, Fecha Última Compra y Fecha Alta Refacción): 10 si es el día hábil anterior o después; 9 si está dentro de los últimos 7 días hábiles; 8 si es del mes en curso; 7 si es del mes anterior; 5 en otro caso o si el campo no tiene fecha válida. El servidor vale 10 si al menos uno de sus tres campos llega al día hábil anterior; si ninguno llega, vale 5. El DMS y el cubo promedian. Un servidor sin movimientos en el mes en curso no se califica.";

/// La última fecha de un servidor en cada campo (`None` si el campo no tiene fecha válida con existencia).
#[derive(Debug, Clone)]
pub struct ServidorConFechas {
    pub servidor: String,
    pub dms: String,
    /// (nombre del campo, su última fecha), en el orden de [`CAMPOS`].
    pub fechas: Vec<(String, Option<NaiveDate>)>,
}

/// Cómo quedó un campo de un servidor.
#[derive(Debug, Clone)]
pub struct CampoDelServidor {
    pub campo: String,
    pub ultimo: Option<NaiveDate>,
    /// `None` si el campo no tiene fecha válida.
    pub escalon: Option<Escalon>,
    pub calificacion: f64,
}

/// Veredicto de un servidor. `None` si no tuvo movimientos en el mes en curso (no se califica).
#[derive(Debug, Clone)]
pub struct VeredictoDeServidor {
    pub servidor: String,
    pub calificacion: Option<f64>,
    pub campos: Vec<CampoDelServidor>,
    pub nota: String,
}

/// Veredicto de un DMS: promedio de sus servidores con nota. `None` si ninguno tiene nota.
#[derive(Debug, Clone)]
pub struct VeredictoDeDms {
    pub dms: String,
    pub calificacion: Option<f64>,
    pub servidores: Vec<VeredictoDeServidor>,
}

/// Resultado del criterio para el cliente: promedio de sus DMS (0 si ninguno tiene nota).
#[derive(Debug, Clone)]
pub struct Veredicto {
    pub calificacion: f64,
    pub dms: Vec<VeredictoDeDms>,
    pub motivo: String,
}

/// Junta las filas de cada campo por servidor: la última fecha de cada campo. `filas_por_campo` trae, por campo (nombre
/// en el mismo orden que [`CAMPOS`]), sus filas ya leídas (servidor, fecha, existencia). Devuelve los servidores con
/// movimientos y los del DMS sin movimientos en el mes en curso.
pub fn fechas_por_servidor(
    filas_por_campo: &[(&str, Vec<FilaDeInventario>)],
    dms_de: &BTreeMap<String, String>,
) -> (Vec<ServidorConFechas>, Vec<SinInformacion>) {
    let todas: Vec<FilaDeInventario> = filas_por_campo.iter().flat_map(|(_, filas)| filas.iter().cloned()).collect();
    let presentes = observar(&todas, dms_de);
    let sin_informacion = servidores_sin_informacion(&presentes, dms_de);
    let observados_por_campo: Vec<(&str, Vec<ServidorObservado>)> =
        filas_por_campo.iter().map(|(nombre, filas)| (*nombre, observar(filas, dms_de))).collect();

    let servidores = presentes
        .iter()
        .map(|observado| ServidorConFechas {
            servidor: observado.servidor.clone(),
            dms: observado.dms.clone(),
            fechas: observados_por_campo
                .iter()
                .map(|(nombre, observados)| (nombre.to_string(), ultima_fecha(observados, &observado.servidor)))
                .collect(),
        })
        .collect();
    (servidores, sin_informacion)
}

/// La fecha máxima de un servidor en un campo, si tiene movimientos con fecha válida.
fn ultima_fecha(observados: &[ServidorObservado], servidor: &str) -> Option<NaiveDate> {
    observados
        .iter()
        .find(|observado| observado.servidor == servidor)
        .and_then(|observado| observado.sucursales.iter().flat_map(|s| s.movimientos.iter().map(|m| m.fecha)).max())
}

/// Califica «información actualizada» por servidor, DMS y cubo.
pub fn informacion_actualizada(
    servidores: &[ServidorConFechas],
    sin_informacion: &[SinInformacion],
    fecha_esperada: NaiveDate,
    hoy: NaiveDate,
) -> Veredicto {
    let ventana = ultimos_dias_habiles(fecha_esperada, DIAS_HABILES_DE_LA_VENTANA);
    let mut por_dms: BTreeMap<String, Vec<VeredictoDeServidor>> = BTreeMap::new();

    for servidor in servidores {
        let campos: Vec<CampoDelServidor> = servidor
            .fechas
            .iter()
            .map(|(campo, ultimo)| match ultimo {
                Some(fecha) => {
                    let escalon = escalon_de_ultima_fecha(*fecha, fecha_esperada, hoy, &ventana);
                    CampoDelServidor {
                        campo: campo.clone(),
                        ultimo: Some(*fecha),
                        escalon: Some(escalon),
                        calificacion: escalon.calificacion(),
                    }
                }
                None => CampoDelServidor {
                    campo: campo.clone(),
                    ultimo: None,
                    escalon: None,
                    calificacion: CALIFICACION_MALA,
                },
            })
            .collect();
        // Basta con que un campo llegue al día hábil anterior para que el servidor valga 10; si ninguno llega, 5.
        let calificacion = (!campos.is_empty()).then(|| {
            if campos.iter().any(|c| c.calificacion >= CALIFICACION_DIEZ) { CALIFICACION_DIEZ } else { CALIFICACION_MALA }
        });
        por_dms.entry(servidor.dms.clone()).or_default().push(VeredictoDeServidor {
            servidor: servidor.servidor.clone(),
            calificacion,
            nota: nota_de_servidor(&campos, fecha_esperada),
            campos,
        });
    }
    for faltante in sin_informacion {
        por_dms.entry(faltante.dms.clone()).or_default().push(VeredictoDeServidor {
            servidor: faltante.servidor.clone(),
            calificacion: None,
            campos: Vec::new(),
            nota: "Sin movimientos con existencia en el mes en curso: no se califica.".to_string(),
        });
    }

    let dms: Vec<VeredictoDeDms> = por_dms
        .into_iter()
        .map(|(nombre, servidores)| {
            let calificaciones: Vec<f64> = servidores.iter().filter_map(|s| s.calificacion).collect();
            VeredictoDeDms { dms: nombre, calificacion: promedio_opcional(&calificaciones), servidores }
        })
        .collect();

    let calificaciones_de_dms: Vec<f64> = dms.iter().filter_map(|d| d.calificacion).collect();
    if calificaciones_de_dms.is_empty() {
        return Veredicto {
            calificacion: 0.0,
            dms,
            motivo: "Sin servidores con fechas de Inventario Refacciones en el mes en curso.".to_string(),
        };
    }
    let calificacion = promedio(&calificaciones_de_dms);
    let motivo = motivo_del_cubo(&dms);
    Veredicto { calificacion, dms, motivo }
}

/// «Por campo: Fecha Última Venta: 2026/12/14 (10); … Vale 10: llega al día hábil anterior (2026/12/14) en: Fecha Última Venta.»
fn nota_de_servidor(campos: &[CampoDelServidor], fecha_esperada: NaiveDate) -> String {
    if campos.is_empty() {
        return String::new();
    }
    let partes: Vec<String> = campos
        .iter()
        .map(|c| match (c.ultimo, c.escalon) {
            (Some(fecha), Some(escalon)) => format!("{}: {} ({:.0})", c.campo, formato_dia(fecha), escalon.calificacion()),
            _ => format!("{}: sin fecha válida (5)", c.campo),
        })
        .collect();
    let mut texto = format!("Por campo: {}.", partes.join("; "));
    let al_dia: Vec<&str> = campos.iter().filter(|c| c.calificacion >= CALIFICACION_DIEZ).map(|c| c.campo.as_str()).collect();
    if al_dia.is_empty() {
        texto.push_str(&format!(
            " Vale 5 porque ninguno de sus tres campos llega al día hábil anterior ({}).",
            formato_dia(fecha_esperada)
        ));
    } else {
        texto.push_str(&format!(
            " Vale 10: llega al día hábil anterior ({}) en: {}.",
            formato_dia(fecha_esperada),
            al_dia.join(", ")
        ));
    }
    texto
}

/// Cuántos servidores sacaron 10 y cuántos menos, y cuántos no se califican.
fn motivo_del_cubo(dms: &[VeredictoDeDms]) -> String {
    let todos: Vec<&VeredictoDeServidor> = dms.iter().flat_map(|d| d.servidores.iter()).collect();
    let calificados: Vec<f64> = todos.iter().filter_map(|s| s.calificacion).collect();
    let diez = calificados.iter().filter(|c| **c >= CALIFICACION_DIEZ).count();
    let menos = calificados.len() - diez;
    // La explicación de por qué se saca menos solo se escribe si algún servidor sacó menos.
    let porque = if menos > 0 { " (ninguno de sus tres campos de fecha está al día)" } else { "" };
    let mut motivo = format!(
        "De {} servidores calificados, {diez} sacan 10 y {menos} sacan menos{porque}. El DMS y el cubo promedian.",
        calificados.len()
    );
    let sin_nota = todos.len() - calificados.len();
    if sin_nota > 0 {
        motivo.push_str(&format!(" {sin_nota} servidor(es) sin movimientos en el mes en curso no se califican."));
    }
    motivo
}

const CALIFICACION_DIEZ: f64 = 10.0;

/// Promedio redondeado a dos decimales. Lista vacía = 0.
fn promedio(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    let suma: f64 = valores.iter().sum();
    ((suma / valores.len() as f64) * 100.0).round() / 100.0
}

/// Como [`promedio`], pero `None` si no hay valores (un DMS sin nota no tiene calificación).
fn promedio_opcional(valores: &[f64]) -> Option<f64> {
    if valores.is_empty() {
        None
    } else {
        Some(promedio(valores))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    /// Hoy es martes 15 de diciembre de 2026; el día hábil anterior es el lunes 14.
    fn hoy() -> NaiveDate {
        dia(2026, 12, 15)
    }

    fn esperada() -> NaiveDate {
        dia(2026, 12, 14)
    }

    fn servidor(nombre: &str, fechas: [Option<NaiveDate>; 3]) -> ServidorConFechas {
        ServidorConFechas {
            servidor: nombre.to_string(),
            dms: "X".to_string(),
            fechas: CAMPOS.iter().zip(fechas).map(|((_, campo), fecha)| (campo.to_string(), fecha)).collect(),
        }
    }

    fn calificacion_de(servidor: ServidorConFechas) -> Option<f64> {
        informacion_actualizada(&[servidor], &[], esperada(), hoy()).dms[0].servidores[0].calificacion
    }

    #[test]
    fn los_tres_campos_al_dia_valen_diez() {
        assert_eq!(calificacion_de(servidor("A", [Some(dia(2026, 12, 14)), Some(dia(2026, 12, 14)), Some(dia(2026, 12, 15))])), Some(10.0));
    }

    #[test]
    fn basta_un_campo_al_dia_para_valer_diez() {
        let al_dia = Some(dia(2026, 12, 14));
        let atrasado = Some(dia(2026, 12, 10));
        // Solo la venta, solo la compra o solo el alta: en los tres casos vale 10, aunque los otros no lleguen.
        for fechas in [[al_dia, atrasado, atrasado], [atrasado, al_dia, None], [None, atrasado, al_dia]] {
            assert_eq!(calificacion_de(servidor("A", fechas)), Some(10.0), "{fechas:?}");
        }
    }

    #[test]
    fn la_nota_dice_que_campo_esta_al_dia() {
        let veredicto = informacion_actualizada(
            &[servidor("A", [Some(dia(2026, 12, 14)), None, Some(dia(2026, 12, 10))])],
            &[],
            esperada(),
            hoy(),
        );
        let a = &veredicto.dms[0].servidores[0];
        assert!(a.nota.contains("Fecha Última Compra: sin fecha válida (5)"), "{}", a.nota);
        assert!(a.nota.contains("Vale 10: llega al día hábil anterior"), "{}", a.nota);
        assert!(a.nota.ends_with("en: Fecha Última Venta."), "{}", a.nota);
    }

    #[test]
    fn ningun_campo_al_dia_vale_cinco() {
        // Semana pasada (9), mes anterior (7) y sin fecha: ninguno llega, así que vale 5.
        let veredicto = informacion_actualizada(
            &[servidor("A", [Some(dia(2026, 12, 10)), Some(dia(2026, 11, 30)), None])],
            &[],
            esperada(),
            hoy(),
        );
        let a = &veredicto.dms[0].servidores[0];
        assert_eq!(a.calificacion, Some(5.0));
        assert!(a.nota.contains("Vale 5 porque ninguno de sus tres campos llega"), "{}", a.nota);
    }

    #[test]
    fn el_dms_y_el_cubo_promedian_y_el_sin_movimientos_no_cuenta() {
        let veredicto = informacion_actualizada(
            &[
                servidor("A", [Some(dia(2026, 12, 14)); 3]),
                servidor("B", [None, None, None]),
            ],
            &[SinInformacion { servidor: "C".into(), dms: "X".into() }],
            esperada(),
            hoy(),
        );
        // A vale 10; B vale 5; C no se califica: el DMS promedia 7.5 y el cubo lo mismo.
        assert_eq!(veredicto.dms[0].calificacion, Some(7.5));
        assert_eq!(veredicto.calificacion, 7.5);
        let c = veredicto.dms[0].servidores.iter().find(|s| s.servidor == "C").expect("C");
        assert_eq!(c.calificacion, None);
        assert!(veredicto.motivo.contains("1 servidor(es) sin movimientos"), "{}", veredicto.motivo);
    }

    #[test]
    fn sin_servidores_vale_cero() {
        let veredicto = informacion_actualizada(&[], &[], esperada(), hoy());
        assert_eq!(veredicto.calificacion, 0.0);
        assert!(veredicto.dms.is_empty());
    }

    #[test]
    fn las_fechas_se_juntan_por_servidor_y_campo() {
        let fila = |servidor: &str, fecha: &str| FilaDeInventario {
            servidor: servidor.to_string(),
            sucursal: None,
            fecha: fecha.to_string(),
            unidades: 2.0,
        };
        let filas_por_campo = vec![
            ("Fecha Última Venta", vec![fila("A", "2026-12-14"), fila("A", "2026-12-01")]),
            ("Fecha Última Compra", vec![fila("A", "2026-12-14")]),
            ("Fecha Alta Refacción", vec![fila("B", "2026-12-14")]),
        ];
        let dms = BTreeMap::from([("A".to_string(), "X".to_string()), ("B".to_string(), "X".to_string()), ("C".to_string(), "X".to_string())]);
        let (servidores, sin) = fechas_por_servidor(&filas_por_campo, &dms);
        let a = servidores.iter().find(|s| s.servidor == "A").expect("A");
        assert_eq!(a.fechas[0].1, Some(dia(2026, 12, 14)), "la máxima de la venta");
        assert_eq!(a.fechas[2].1, None, "A no tiene alta");
        assert_eq!(sin.len(), 1);
        assert_eq!(sin[0].servidor, "C");
    }
}
