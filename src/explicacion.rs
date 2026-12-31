//! Por qué salió cada calificación: el texto lo arma el agente y el backend solo lo muestra.
//!
//! Cada servidor sale con `explicacion` (una línea por cada cosa que no cumplió, con sus cifras) y `resumen` (lo mismo
//! en una línea corta, para la tabla del DMS). La explicación en palabras es la `nota` del servidor; aquí va el detalle.
//! Se llena en un solo lugar, `salida::cubo`, para todos los cubos y criterios.

use crate::salida::{CriterioDelArchivo, ServidorDelArchivo};

const INFORMACION_ACTUALIZADA: &str = "Información actualizada";
const NULLS: &str = "Nulls, NA o vacíos";
const SERVICIO: &str = "Venta Servicio y Refacciones";

const SIN_REGISTROS_DEL_MES: &str =
    "Sin registros este mes para evaluar este criterio: sin nota, no cuenta en la calificación del DMS.";
const SIN_INFORMACION_EN_LA_VENTANA: &str =
    "Sin información en la ventana de revisión: sin nota, no cuenta en la calificación del DMS.";
const SIN_INCUMPLIMIENTOS: &str = "Sin incumplimientos en este criterio.";
/// El JSON nunca guarda menos de 5 (`salida::piso_calificacion`): si la cuenta dio menos, el texto lo tiene que decir.
const MINIMA: f64 = 5.0;
const AVISO_DE_MINIMA: &str = "La calificación mínima es 5, así que queda en 5.";

/// Cuántas claves o grupos se citan; el resto se cuenta.
const EJEMPLOS: usize = 20;

/// Llena `explicacion` y `resumen` de todos los servidores del cubo.
pub fn explicar(cubo: &str, criterios: &mut [CriterioDelArchivo]) {
    for criterio in criterios.iter_mut() {
        avisar_minima(&mut criterio.motivo, criterio.calificacion);
        for dms in criterio.dms.iter_mut() {
            for servidor in dms.servidores.iter_mut() {
                let (explicacion, resumen) = del_servidor(cubo, &criterio.criterio, servidor);
                servidor.explicacion = Some(explicacion);
                servidor.resumen = Some(resumen);
                let calificacion = servidor.calificacion;
                if let Some(nota) = servidor.nota.as_mut() {
                    avisar_minima(nota, calificacion);
                }
            }
        }
    }
}

fn avisar_minima(texto: &mut String, calificacion: Option<f64>) {
    if calificacion.is_some_and(|c| c < MINIMA) && !texto.contains("mínima") {
        texto.push(' ');
        texto.push_str(AVISO_DE_MINIMA);
    }
}

/// Cifra con separador de miles; sin decimales si es entera.
fn cifra(valor: f64) -> String {
    let texto = if valor.fract().abs() < 1e-9 { format!("{:.0}", valor.abs()) } else { format!("{:.2}", valor.abs()) };
    let (entero, decimal) = texto.split_once('.').map_or((texto.as_str(), None), |(e, d)| (e, Some(d)));
    let mut con_comas = String::new();
    for (indice, digito) in entero.chars().enumerate() {
        if indice > 0 && (entero.len() - indice) % 3 == 0 {
            con_comas.push(',');
        }
        con_comas.push(digito);
    }
    let signo = if valor < 0.0 { "-" } else { "" };
    match decimal {
        Some(decimal) => format!("{signo}{con_comas}.{decimal}"),
        None => format!("{signo}{con_comas}"),
    }
}

/// «1 fila», «4 filas».
fn cantidad(valor: f64, singular: &str, plural: &str) -> String {
    if (valor - 1.0).abs() < 1e-9 {
        format!("1 {singular}")
    } else {
        format!("{} {plural}", cifra(valor))
    }
}

fn citadas(valores: &[String]) -> String {
    let citadas = valores.iter().take(EJEMPLOS).cloned().collect::<Vec<_>>().join(", ");
    if valores.len() > EJEMPLOS { format!("{citadas}…") } else { citadas }
}

/// Las primeras líneas y, si sobran, cuántas faltan.
fn recortadas(mut lineas: Vec<String>) -> Vec<String> {
    if lineas.len() > EJEMPLOS {
        let sobran = lineas.len() - EJEMPLOS;
        lineas.truncate(EJEMPLOS);
        lineas.push(format!("Y {sobran} más."));
    }
    lineas
}

fn del_servidor(cubo: &str, criterio: &str, servidor: &ServidorDelArchivo) -> (Vec<String>, String) {
    let actualizada = criterio == INFORMACION_ACTUALIZADA;
    if servidor.sin_registros == Some(true) {
        let linea = if actualizada { SIN_INFORMACION_EN_LA_VENTANA } else { SIN_REGISTROS_DEL_MES };
        // Si la nota ya dice por qué (Objetivos), se repite esa en vez de la frase general.
        return (vec![servidor.nota.clone().unwrap_or_else(|| linea.to_string())], String::new());
    }

    // Información actualizada: la nota ya dice la fecha y la regla que se le aplicó; sin ella, al menos la fecha.
    if actualizada {
        let lineas = match (&servidor.nota, &servidor.ultimo_dia) {
            (None, Some(dia)) => vec![format!("Su último día con información es {dia}.")],
            _ => Vec::new(),
        };
        return (lineas, String::new());
    }

    if let Some(items) = &servidor.items {
        let que = if criterio == NULLS { "nulos, NA o vacíos" } else { "NA" };
        let fallan: Vec<_> = items.iter().filter(|item| !item.cumple).collect();
        let mut lineas: Vec<String> = fallan
            .iter()
            .map(|item| {
                let valores = if item.valores_encontrados.is_empty() {
                    String::new()
                } else {
                    format!(" (valores: {})", item.valores_encontrados.join(", "))
                };
                format!("«{}»: {} con {que}{valores}.", item.dimension, cantidad(item.filas_con_na as f64, "fila", "filas"))
            })
            .collect();
        if items.is_empty() {
            lineas.push(SIN_INCUMPLIMIENTOS.to_string());
        }
        let resumen = fallan
            .iter()
            .map(|item| {
                let primeros: Vec<&str> = item.valores_encontrados.iter().take(3).map(String::as_str).collect();
                let con = if primeros.is_empty() { String::new() } else { format!(" con «{}»", primeros.join(", ")) };
                format!("{}: {}{con}", item.dimension, cantidad(item.filas_con_na as f64, "fila", "filas"))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        return (lineas, resumen);
    }

    if let Some(grupos) = &servidor.duplicados {
        let lineas = grupos
            .iter()
            .map(|g| {
                let unidades = cantidad(g.unidades, "unidad", "unidades");
                format!("VIN {} en {} ({}): {unidades}; debía ser una.", g.vin, g.sucursal, g.companias)
            })
            .collect();
        let resumen = grupos
            .iter()
            .take(EJEMPLOS)
            .map(|g| format!("VIN {}: {} (debía ser 1)", g.vin, cantidad(g.unidades, "unidad", "unidades")))
            .collect::<Vec<_>>()
            .join(" · ");
        return (recortadas(lineas), resumen);
    }

    if let Some(ordenes) = &servidor.ordenes_duplicadas {
        let lineas = ordenes
            .iter()
            .map(|o| {
                format!(
                    "Orden {} con factura {} en {} ({}): {}; debía ser una.",
                    o.folio_orden,
                    o.folio_factura,
                    o.sucursal,
                    o.compania,
                    cantidad(o.ordenes, "orden facturada", "órdenes facturadas")
                )
            })
            .collect();
        let resumen = match ordenes.len() {
            0 => String::new(),
            total => format!("{} con más de 1 orden facturada", cantidad(total as f64, "grupo", "grupos")),
        };
        return (recortadas(lineas), resumen);
    }

    if let Some(companias) = &servidor.companias {
        let fallan: Vec<_> = companias.iter().filter(|c| !c.cumple).collect();
        let lineas = fallan
            .iter()
            .map(|c| {
                let cifras = if cubo == SERVICIO {
                    format!("cancelaciones ${} de una venta total de ${}", cifra(c.unidades_canceladas.round()), cifra(c.unidades_netas.round()))
                } else {
                    format!("{} de {} netas", cifra(c.unidades_canceladas), cantidad(c.unidades_netas, "unidad", "unidades"))
                };
                format!("{}: {:.1}% de cancelación ({cifras}); el máximo es 10%.", c.compania, c.porcentaje_cancelacion)
            })
            .collect();
        let resumen = fallan
            .iter()
            .map(|c| format!("{}: {:.1}% de cancelación (máximo 10%)", c.compania, c.porcentaje_cancelacion))
            .collect::<Vec<_>>()
            .join(" · ");
        return (lineas, resumen);
    }

    if let Some(campos) = &servidor.campos {
        let fallan: Vec<_> = campos.iter().filter(|c| !c.cumple).collect();
        let lineas = fallan
            .iter()
            .map(|c| {
                let filas = cantidad(c.valores_incumplidos as f64, "fila", "filas");
                let valor = c.ejemplo_incumplido.as_ref().map(|v| format!(" con «{v}»")).unwrap_or_default();
                // Solo a un campo de fecha se le pide formato de fecha; los demás nada más deben venir bien capturados.
                let debia = if c.tipo == "fecha" { " Debe ser una fecha AAAA-MM-DD." } else { "" };
                format!("«{}»: {filas}{valor}.{debia}", c.nombre)
            })
            .collect();
        let resumen = fallan
            .iter()
            .map(|c| {
                let filas = cantidad(c.valores_incumplidos as f64, "fila", "filas");
                let valor = c.ejemplo_incumplido.as_ref().map(|v| format!(" con «{v}»")).unwrap_or_default();
                format!("«{}»: {filas}{valor}", c.nombre)
            })
            .collect::<Vec<_>>()
            .join(" · ");
        return (recortadas(lineas), resumen);
    }

    if let Some(sin_prefijo) = &servidor.claves_sin_prefijo {
        let evaluados = servidor.clientes_evaluados.unwrap_or(sin_prefijo.len()) as f64;
        let mut lineas = Vec::new();
        if !sin_prefijo.is_empty() {
            lineas.push(format!(
                "Claves del mes sin prefijo ({} de {}): {}.",
                sin_prefijo.len(),
                cifra(evaluados),
                citadas(sin_prefijo)
            ));
        }
        if let Some(registros) = servidor.registros_na.as_ref().filter(|r| !r.is_empty()) {
            lineas.push(format!("Registro con NA que no entra en la evaluación: {}.", citadas(registros)));
        }
        if let Some(claves) = servidor.claves_con_advertencia.as_ref().filter(|c| !c.is_empty()) {
            lineas.push(format!(
                "Advertencia: el nombre del cliente «NA» está mal homologado en {}, pero su prefijo cumple.",
                citadas(claves)
            ));
        }
        if lineas.is_empty() {
            lineas.push(SIN_INCUMPLIMIENTOS.to_string());
        }
        let resumen = if sin_prefijo.is_empty() {
            String::new()
        } else {
            format!("{} de {} claves sin prefijo", sin_prefijo.len(), cifra(evaluados))
        };
        return (lineas, resumen);
    }

    // Los demás criterios (finanzas, lealtad, puntos…) lo dicen todo en la nota.
    (Vec::new(), String::new())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::salida::servidor_sin_registros;
    use crate::venta_autos::homologacion::ItemDeHomologacion;

    #[test]
    fn un_servidor_sin_registros_dice_por_que_no_se_califica() {
        let servidor = servidor_sin_registros("A");
        assert_eq!(del_servidor("CxC", NULLS, &servidor).0, vec![SIN_REGISTROS_DEL_MES.to_string()]);
        assert_eq!(del_servidor("CxC", INFORMACION_ACTUALIZADA, &servidor).0, vec![SIN_INFORMACION_EN_LA_VENTANA.to_string()]);
    }

    #[test]
    fn homologacion_y_nulls_dicen_la_dimension_las_filas_y_los_valores() {
        let mut servidor = servidor_sin_registros("A");
        servidor.sin_registros = None;
        servidor.items = Some(vec![ItemDeHomologacion {
            dimension: "Sucursal".to_string(),
            filas_con_na: 4,
            cumple: false,
            valores_encontrados: vec!["*NA".to_string()],
            ejemplos: Vec::new(),
            filas_evaluadas: Some(10),
        }]);
        let (lineas, resumen) = del_servidor("CxC", NULLS, &servidor);
        assert_eq!(lineas, vec!["«Sucursal»: 4 filas con nulos, NA o vacíos (valores: *NA).".to_string()]);
        assert_eq!(resumen, "Sucursal: 4 filas con «*NA»");
    }

    #[test]
    fn una_cuenta_menor_a_cinco_dice_que_queda_en_la_minima() {
        let mut texto = "Calificación 0.".to_string();
        avisar_minima(&mut texto, Some(0.0));
        assert_eq!(texto, format!("Calificación 0. {AVISO_DE_MINIMA}"));
        let mut texto = "Vale 9.".to_string();
        avisar_minima(&mut texto, Some(9.0));
        assert_eq!(texto, "Vale 9.");
    }

    #[test]
    fn las_cifras_llevan_separador_de_miles() {
        assert_eq!(cifra(1234567.0), "1,234,567");
        assert_eq!(cifra(-1234.5), "-1,234.50");
        assert_eq!(cantidad(1.0, "fila", "filas"), "1 fila");
    }
}
