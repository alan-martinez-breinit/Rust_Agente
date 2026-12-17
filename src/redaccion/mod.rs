//! Redacción de las notas de «Información actualizada» con Claude Code.
//!
//! El evaluador junta las notas de un cubo, pide a Claude Code que las reescriba en un lenguaje directo y lee la
//! respuesta. Una nota reescrita solo se acepta si conserva los datos de la original: las mismas fechas, los mismos
//! números y los mismos nombres de sucursal, y no trae números nuevos. Cualquier nota que no pase la validación (o si
//! Claude Code no responde) se queda con el texto fijo del evaluador.
//!
//! Esta parte es pura: no lanza procesos. La llamada a Claude Code vive aparte.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::salida::CriterioDelArchivo;

/// Una nota que se va a reescribir.
#[derive(Debug, Clone, PartialEq)]
pub struct NotaPorRedactar {
    /// Identificador para volver a casar la respuesta con la nota.
    pub id: usize,
    /// El texto fijo que sale del evaluador.
    pub texto: String,
    /// La calificación del servidor (10, 9, 8, 7 o 5).
    pub calificacion: f64,
    /// Los nombres de sucursal que pueden aparecer en la nota.
    pub sucursales: Vec<String>,
}

/// Las instrucciones y las notas en JSON, para mandarlas a Claude Code.
pub fn instrucciones(notas: &[NotaPorRedactar]) -> String {
    let datos: Vec<Value> = notas
        .iter()
        .map(|nota| {
            json!({
                "id": nota.id,
                "nota": nota.texto,
                "calificacion": nota.calificacion.round() as i64,
                "sucursales": nota.sucursales,
            })
        })
        .collect();
    let lista = serde_json::to_string(&datos).unwrap_or_else(|_| "[]".to_string());
    format!(
        "Reescribe cada nota para que se lea directo, en español claro, en dos frases como máximo. \
         Si la calificación no tiene decimales, escríbela como entero (5 y no 5.00). Usa solo los datos que ya trae la nota: no agregues, no quites y no cambies fechas, números, \
         calificaciones ni nombres de sucursal. Responde únicamente con un arreglo JSON con la forma \
         [{{\"id\": 1, \"nota\": \"...\"}}], sin texto antes ni después.\n\nNotas:\n{lista}"
    )
}

/// Saca el arreglo `[{"id": .., "nota": ..}]` de la respuesta, aunque venga con texto alrededor. `None` si no hay un
/// arreglo válido.
pub fn leer_respuesta(texto: &str) -> Option<Vec<(usize, String)>> {
    let inicio = texto.find('[')?;
    let fin = texto.rfind(']')?;
    if fin < inicio {
        return None;
    }
    let arreglo: Value = serde_json::from_str(&texto[inicio..=fin]).ok()?;
    let mut salida = Vec::new();
    for objeto in arreglo.as_array()? {
        let id = objeto.get("id").and_then(Value::as_u64)? as usize;
        let nota = objeto.get("nota").and_then(Value::as_str)?.trim().to_string();
        salida.push((id, nota));
    }
    Some(salida)
}

/// Las notas reescritas que conservan los datos de su original. Las demás no entran en el mapa.
pub fn notas_validas(originales: &[NotaPorRedactar], respuesta: &[(usize, String)]) -> BTreeMap<usize, String> {
    let propuestas: BTreeMap<usize, &str> = respuesta.iter().map(|(id, nota)| (*id, nota.as_str())).collect();
    originales
        .iter()
        .filter_map(|original| {
            let nueva = propuestas.get(&original.id)?;
            conserva_los_datos(original, nueva).then(|| (original.id, nueva.to_string()))
        })
        .collect()
}

/// `true` si la reescritura tiene las mismas fechas, los mismos números y las mismas sucursales que la original, sin
/// números nuevos y dentro de un largo razonable.
pub fn conserva_los_datos(original: &NotaPorRedactar, nueva: &str) -> bool {
    let nueva = nueva.trim();
    if nueva.is_empty() || nueva.chars().count() > 600 {
        return false;
    }
    let numeros_originales = numeros(&original.texto);
    let numeros_nuevos = numeros(nueva);
    // Todo número de la original debe seguir; ningún número nuevo puede aparecer.
    if !numeros_originales.iter().all(|n| numeros_nuevos.contains(n)) {
        return false;
    }
    let calificacion = format!("{:.0}", original.calificacion);
    if !numeros_nuevos.iter().all(|n| numeros_originales.contains(n) || *n == calificacion) {
        return false;
    }
    if !fechas(&original.texto).iter().all(|f| nueva.contains(f.as_str())) {
        return false;
    }
    original
        .sucursales
        .iter()
        .filter(|sucursal| original.texto.contains(sucursal.as_str()))
        .all(|sucursal| nueva.contains(sucursal.as_str()))
}

/// Cada secuencia de dígitos del texto, sin repetir.
fn numeros(texto: &str) -> BTreeSet<String> {
    texto
        .split(|c: char| !c.is_ascii_digit())
        .filter(|trozo| !trozo.is_empty())
        .map(str::to_string)
        .collect()
}

/// Las fechas con forma `AAAA/MM/DD` que aparecen en el texto.
fn fechas(texto: &str) -> Vec<String> {
    let caracteres: Vec<char> = texto.chars().collect();
    let mut salida = Vec::new();
    for i in 0..caracteres.len().saturating_sub(9) {
        let trozo = &caracteres[i..i + 10];
        let forma_ok = trozo.iter().enumerate().all(|(j, c)| match j {
            4 | 7 => *c == '/',
            _ => c.is_ascii_digit(),
        });
        if forma_ok {
            salida.push(trozo.iter().collect());
        }
    }
    salida
}

/// Modelo con el que se redactan las notas en cada corrida.
pub const MODELO: &str = "claude-haiku-5-5";
/// Nivel de esfuerzo con el que se redactan las notas.
pub const ESFUERZO: &str = "medium";
/// Notas por llamada a Claude Code.
pub const TAMANO_DE_LOTE: usize = 25;
/// Tiempo máximo de una llamada a Claude Code; si pasa, la llamada se cancela y se usa el texto fijo.
const TIEMPO_MAXIMO: std::time::Duration = std::time::Duration::from_secs(180);

/// Dónde está el CLI de Claude Code por omisión: la instalación nativa de Windows.
pub fn ejecutable_predeterminado() -> String {
    std::env::var("USERPROFILE")
        .map(|casa| format!("{casa}\\.local\\bin\\claude.exe"))
        .unwrap_or_else(|_| "claude".to_string())
}

/// Saca el texto de respuesta del sobre que devuelve `claude -p --output-format json`.
pub fn texto_del_sobre(salida: &str) -> Result<String, String> {
    let sobre: Value = serde_json::from_str(salida.trim())
        .map_err(|error| format!("la salida de Claude Code no es JSON: {error}"))?;
    if sobre.get("is_error").and_then(Value::as_bool).unwrap_or(false) {
        let motivo = sobre.get("result").and_then(Value::as_str).unwrap_or("error sin detalle");
        return Err(format!("Claude Code no respondió: {motivo}"));
    }
    sobre
        .get("result")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "la salida de Claude Code no trae texto".to_string())
}

/// Llama al CLI de Claude Code en modo de impresión, con Haiku 5.5 y esfuerzo medio, sin herramientas y sin guardar la
/// sesión. Devuelve las notas reescritas por id.
pub fn llamar(ejecutable: &str, notas: &[NotaPorRedactar]) -> Result<Vec<(usize, String)>, String> {
    use std::process::{Command, Stdio};
    let mut hijo = Command::new(ejecutable)
        .arg("-p")
        .arg(instrucciones(notas))
        .args(["--model", MODELO, "--effort", ESFUERZO, "--output-format", "json", "--no-session-persistence", "--tools", ""])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("no se pudo ejecutar {ejecutable}: {error}"))?;

    let inicio = std::time::Instant::now();
    loop {
        match hijo.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {}
            Err(error) => return Err(format!("no se pudo esperar a Claude Code: {error}")),
        }
        if inicio.elapsed() > TIEMPO_MAXIMO {
            let _ = hijo.kill();
            let _ = hijo.wait();
            return Err("Claude Code tardó demasiado y se canceló".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let salida = hijo.wait_with_output().map_err(|error| format!("no se pudo leer la salida de Claude Code: {error}"))?;
    let texto = texto_del_sobre(&String::from_utf8_lossy(&salida.stdout))?;
    leer_respuesta(&texto).ok_or_else(|| "la respuesta de Claude Code no trae el arreglo JSON de notas".to_string())
}

/// Dónde está una nota dentro de un cubo: criterio, DMS y servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PosicionDeNota {
    pub criterio: usize,
    pub dms: usize,
    pub servidor: usize,
}

/// Las notas de todos los criterios de un cubo que tienen calificación, con su posición dentro del cubo.
pub fn notas_del_cubo(criterios: &[CriterioDelArchivo]) -> (Vec<NotaPorRedactar>, Vec<PosicionDeNota>) {
    let mut notas = Vec::new();
    let mut posiciones = Vec::new();
    for (c, criterio) in criterios.iter().enumerate() {
        for (d, dms) in criterio.dms.iter().enumerate() {
            for (s, servidor) in dms.servidores.iter().enumerate() {
                if let (Some(texto), Some(calificacion)) = (&servidor.nota, servidor.calificacion) {
                    notas.push(NotaPorRedactar {
                        id: notas.len(),
                        texto: texto.clone(),
                        calificacion,
                        sucursales: servidor
                            .sucursales
                            .iter()
                            .flatten()
                            .map(|sucursal| sucursal.sucursal.clone())
                            .collect(),
                    });
                    posiciones.push(PosicionDeNota { criterio: c, dms: d, servidor: s });
                }
            }
        }
    }
    (notas, posiciones)
}

/// Reescribe las notas en lotes de `TAMANO_DE_LOTE` con Claude Code. Devuelve las válidas por id y, si una llamada falló,
/// el motivo. Los lotes que ya se hicieron se conservan.
pub fn redactar_en_lotes(notas: &[NotaPorRedactar], ejecutable: &str) -> (BTreeMap<usize, String>, Option<String>) {
    let mut validas = BTreeMap::new();
    for lote in notas.chunks(TAMANO_DE_LOTE) {
        match llamar(ejecutable, lote) {
            Ok(respuesta) => validas.extend(notas_validas(lote, &respuesta)),
            Err(error) => return (validas, Some(error)),
        }
    }
    (validas, None)
}

/// Pone en cada criterio la nota reescrita que quedó válida. Las demás no cambian.
pub fn aplicar_notas(
    criterios: &mut [CriterioDelArchivo],
    posiciones: &[PosicionDeNota],
    validas: &BTreeMap<usize, String>,
) {
    for (id, texto) in validas {
        let posicion = posiciones[*id];
        criterios[posicion.criterio].dms[posicion.dms].servidores[posicion.servidor].nota = Some(texto.clone());
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nota(texto: &str, sucursales: &[&str]) -> NotaPorRedactar {
        NotaPorRedactar {
            id: 1,
            texto: texto.to_string(),
            calificacion: 5.0,
            sucursales: sucursales.iter().map(|s| s.to_string()).collect(),
        }
    }

    const ORIGINAL: &str = "Su FechaFinOP es el día hábil anterior (2026/12/15), pero corre después de medianoche (6 ejecuciones antes y 1067 después). Sucursales al día: Renault San Angel.";

    #[test]
    fn acepta_una_reescritura_que_conserva_los_datos() {
        let original = nota(ORIGINAL, &["Renault San Angel"]);
        let nueva = "El día hábil anterior (2026/12/15) es su FechaFinOP, pero corre después de medianoche: 6 ejecuciones antes y 1067 después. Al día: Renault San Angel.";
        assert!(conserva_los_datos(&original, nueva));
    }

    #[test]
    fn rechaza_un_numero_cambiado_o_nuevo() {
        let original = nota(ORIGINAL, &["Renault San Angel"]);
        let cambiado = "Su FechaFinOP es 2026/12/15, pero corre después de medianoche: 6 ejecuciones antes y 1066 después. Al día: Renault San Angel.";
        assert!(!conserva_los_datos(&original, cambiado));
        let nuevo = "Su FechaFinOP es 2026/12/15, corre después de medianoche con 6 y 1067 ejecuciones y 99 más. Al día: Renault San Angel.";
        assert!(!conserva_los_datos(&original, nuevo));
    }

    #[test]
    fn rechaza_una_fecha_cambiada() {
        let original = nota(ORIGINAL, &["Renault San Angel"]);
        let nueva = "Su FechaFinOP es 2026-12-15, corre después de medianoche: 6 y 1067 ejecuciones. Al día: Renault San Angel.";
        assert!(!conserva_los_datos(&original, nueva));
    }

    #[test]
    fn rechaza_una_sucursal_que_falta() {
        let original = nota(ORIGINAL, &["Renault San Angel"]);
        let nueva = "Su FechaFinOP es 2026/12/15, corre después de medianoche: 6 y 1067 ejecuciones.";
        assert!(!conserva_los_datos(&original, nueva));
    }

    #[test]
    fn rechaza_una_respuesta_vacia_o_muy_larga() {
        let original = nota(ORIGINAL, &[]);
        assert!(!conserva_los_datos(&original, "   "));
        let larga = format!("{ORIGINAL} {}", "x".repeat(700));
        assert!(!conserva_los_datos(&original, &larga));
    }

    #[test]
    fn lee_el_arreglo_aunque_venga_con_texto_alrededor() {
        let texto = "Aquí va:\n[{\"id\": 1, \"nota\": \"Hola\"}, {\"id\": 2, \"nota\": \"Adiós\"}]\nGracias";
        assert_eq!(
            leer_respuesta(texto),
            Some(vec![(1, "Hola".to_string()), (2, "Adiós".to_string())])
        );
        assert_eq!(leer_respuesta("sin arreglo"), None);
        assert_eq!(leer_respuesta("[{\"id\": \"x\", \"nota\": \"a\"}]"), None);
    }

    #[test]
    fn solo_se_aceptan_las_notas_validas() {
        let originales = vec![
            NotaPorRedactar { id: 1, ..nota(ORIGINAL, &["Renault San Angel"]) },
            NotaPorRedactar { id: 2, ..nota("Sin datos (2026/12/15).", &[]) },
        ];
        let respuesta = vec![
            (1, "Al día: Renault San Angel. Su FechaFinOP es 2026/12/15, corre después de medianoche: 6 y 1067 ejecuciones.".to_string()),
            (2, "Sin datos el 2026/12/16.".to_string()),
        ];
        let validas = notas_validas(&originales, &respuesta);
        assert!(validas.contains_key(&1));
        assert!(!validas.contains_key(&2));
    }

    #[test]
    fn el_sobre_de_claude_code_da_el_texto_o_el_error() {
        let exito = r#"{"type":"result","is_error":false,"result":"[{\"id\": 1, \"nota\": \"Hola\"}]"}"#;
        assert_eq!(texto_del_sobre(exito).expect("texto"), "[{\"id\": 1, \"nota\": \"Hola\"}]");
        let error = r#"{"type":"result","is_error":true,"api_error":"no_credential","result":"Not logged in"}"#;
        assert!(texto_del_sobre(error).expect_err("error").contains("Not logged in"));
        assert!(texto_del_sobre("no es json").is_err());
    }

    #[test]
    fn las_instrucciones_llevan_las_notas_en_json() {
        let texto = instrucciones(&[nota(ORIGINAL, &["Renault San Angel"])]);
        assert!(texto.contains("\"id\":1"));
        assert!(texto.contains("Renault San Angel"));
    }
}
