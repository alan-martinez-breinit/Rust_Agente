//! Regla de calificación del Criterio 1: todo o nada.
//!
//! Única responsabilidad: decidir los puntos del cubo a partir de los servidores
//! observados. No consulta la red ni escribe archivos.
//!
//! Regla del criterio: el `date_key` (dimensión `dia`) de cada servidor debe
//! llegar al día hábil anterior, sobre el indicador de unidades vendidas netas.
//! Con un solo servidor atrasado, todo el criterio vale 0.

use chrono::NaiveDate;

use super::api_de_artus::ServidorObservado;
use super::calendario::{formatear_date_key, leer_date_key};

/// Veredicto de un servidor (Company) del cubo.
#[derive(Debug)]
pub(crate) struct VeredictoDeServidor {
    pub(crate) servidor: String,
    /// `date_key` más reciente del servidor, tal como lo devuelve el cubo.
    pub(crate) date_key: Option<String>,
    pub(crate) calificacion: u8,
    pub(crate) motivo: String,
    pub(crate) dias: Vec<String>,
}

/// Califica el cubo: 10 si todos los servidores llegan al día hábil anterior,
/// 0 si uno solo se queda atrás (o si no hay servidores con datos).
pub(crate) fn calificar_servidores(
    observados: &[ServidorObservado],
    date_key_esperado: NaiveDate,
) -> (u8, String, Vec<VeredictoDeServidor>) {
    if observados.is_empty() {
        return (
            0,
            "Sin datos: ningún servidor reporta unidades vendidas netas en la ventana."
                .to_string(),
            Vec::new(),
        );
    }

    let esperado = formatear_date_key(date_key_esperado);
    let veredictos: Vec<VeredictoDeServidor> = observados
        .iter()
        .map(|observado| calificar_servidor(observado, date_key_esperado))
        .collect();

    let atrasados: Vec<&VeredictoDeServidor> = veredictos
        .iter()
        .filter(|veredicto| veredicto.calificacion < 10)
        .collect();

    if atrasados.is_empty() {
        (
            10,
            format!(
                "Todos los {} servidores están al día: su date_key llega a {esperado}.",
                veredictos.len()
            ),
            veredictos,
        )
    } else {
        let nombres: Vec<&str> = atrasados
            .iter()
            .map(|veredicto| veredicto.servidor.as_str())
            .collect();
        (
            0,
            format!(
                "{} de {} servidores no están al día anterior hábil ({esperado}): {}. Un solo servidor atrasado invalida todo el criterio.",
                atrasados.len(),
                veredictos.len(),
                nombres.join(", ")
            ),
            veredictos,
        )
    }
}

/// Califica un servidor por su `date_key` más reciente.
fn calificar_servidor(
    observado: &ServidorObservado,
    date_key_esperado: NaiveDate,
) -> VeredictoDeServidor {
    let esperado = formatear_date_key(date_key_esperado);
    let maximo = observado
        .dias
        .iter()
        .filter_map(|dia| leer_date_key(dia))
        .max();

    let (calificacion, motivo, date_key) = match maximo {
        Some(dia) if dia >= date_key_esperado => (
            10,
            format!(
                "Al día: su date_key más reciente es {} y se esperaba {}.",
                formatear_date_key(dia),
                esperado
            ),
            formatear_date_key(dia),
        ),
        Some(dia) => (
            0,
            format!(
                "Atrasado: su date_key más reciente es {} y se esperaba {}.",
                formatear_date_key(dia),
                esperado
            ),
            formatear_date_key(dia),
        ),
        None => (
            0,
            "Atrasado: ninguno de sus días (date_key) tiene un formato reconocible.".to_string(),
            observado
                .dias
                .last()
                .cloned()
                .unwrap_or_else(|| "sin día".to_string()),
        ),
    };

    VeredictoDeServidor {
        servidor: observado.servidor.clone(),
        date_key: Some(date_key),
        calificacion,
        motivo,
        dias: observado.dias.clone(),
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn dia(anio: i32, mes: u32, numero: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(anio, mes, numero).expect("fecha válida")
    }

    fn servidor(nombre: &str, dias: &[&str]) -> ServidorObservado {
        ServidorObservado {
            servidor: nombre.to_string(),
            dias: dias.iter().map(|dia| dia.to_string()).collect(),
        }
    }

    fn esperado() -> NaiveDate {
        dia(2026, 12, 7)
    }

    #[test]
    fn sin_servidores_vale_cero() {
        let (calificacion, motivo, veredictos) = calificar_servidores(&[], esperado());
        assert_eq!(calificacion, 0);
        assert!(motivo.contains("Sin datos"));
        assert!(veredictos.is_empty());
    }

    #[test]
    fn todos_al_dia_vale_diez() {
        let observados = vec![
            servidor("Quiter", &["2026/12/05", "2026/12/07"]),
            servidor("Maya", &["2026/12/07"]),
        ];
        let (calificacion, motivo, veredictos) = calificar_servidores(&observados, esperado());
        assert_eq!(calificacion, 10);
        assert!(motivo.contains("2026/12/07"));
        assert_eq!(veredictos.len(), 2);
        assert!(veredictos.iter().all(|veredicto| veredicto.calificacion == 10));
    }

    #[test]
    fn un_solo_servidor_atrasado_invalida_el_criterio() {
        let observados = vec![
            servidor("Quiter", &["2026/12/07"]),
            servidor("Sena", &["2026/12/03", "2026/12/04"]),
        ];
        let (calificacion, motivo, veredictos) = calificar_servidores(&observados, esperado());
        assert_eq!(calificacion, 0);
        assert!(motivo.contains("1 de 2"));
        assert!(motivo.contains("Sena"));
        assert_eq!(veredictos[0].calificacion, 10);
        assert_eq!(veredictos[1].calificacion, 0);
        assert_eq!(veredictos[1].date_key.as_deref(), Some("2026/12/04"));
    }

    #[test]
    fn un_date_key_adelantado_tambien_cuenta_como_al_dia() {
        let observados = vec![servidor("Honda", &["2026/12/08"])];
        let (calificacion, _, veredictos) = calificar_servidores(&observados, esperado());
        assert_eq!(calificacion, 10);
        assert_eq!(veredictos[0].date_key.as_deref(), Some("2026/12/08"));
    }

    #[test]
    fn un_servidor_sin_dias_reconocibles_esta_atrasado() {
        let observados = vec![servidor("Raro", &["sin fecha"])];
        let (calificacion, _, veredictos) = calificar_servidores(&observados, esperado());
        assert_eq!(calificacion, 0);
        assert!(veredictos[0]
            .motivo
            .contains("tiene un formato reconocible"));
    }
}
