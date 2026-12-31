//! Caché en disco de lo que casi no cambia (el DMS de cada servidor y las claves de
//! Clientes), para no volver a pedirlo en cada corrida con todos los clientes.
//!
//! Se guarda en `cache/` (fuera de git). Un archivo vale mientras no pase su
//! vigencia. `SIN_CACHE=si` lo ignora y fuerza leer todo de nuevo.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const CARPETA: &str = "cache";

/// Contenido guardado de `nombre` si aún está vigente.
pub fn leer(nombre: &str, vigencia: Duration) -> Option<String> {
    if desactivado() {
        return None;
    }
    leer_en(Path::new(CARPETA), nombre, vigencia)
}

/// Guarda `contenido` bajo `nombre`. Un fallo al escribir no detiene la evaluación.
pub fn guardar(nombre: &str, contenido: &str) {
    if desactivado() {
        return;
    }
    let _ = guardar_en(Path::new(CARPETA), nombre, contenido);
}

fn desactivado() -> bool {
    matches!(
        std::env::var("SIN_CACHE").ok().map(|texto| texto.trim().to_lowercase()).as_deref(),
        Some("si" | "sí" | "1" | "true" | "yes")
    )
}

pub fn leer_en(carpeta: &Path, nombre: &str, vigencia: Duration) -> Option<String> {
    let ruta = ruta_de(carpeta, nombre);
    let modificado = fs::metadata(&ruta).ok()?.modified().ok()?;
    let edad = SystemTime::now().duration_since(modificado).ok()?;
    if edad > vigencia {
        return None;
    }
    fs::read_to_string(ruta).ok()
}

pub fn guardar_en(carpeta: &Path, nombre: &str, contenido: &str) -> io::Result<()> {
    fs::create_dir_all(carpeta)?;
    // Se escribe en un archivo aparte y se renombra: si otra corrida en paralelo lee el caché a la vez, nunca ve un
    // archivo a medias.
    let destino = ruta_de(carpeta, nombre);
    let temporal = destino.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temporal, contenido)?;
    fs::rename(&temporal, &destino).inspect_err(|_| {
        let _ = fs::remove_file(&temporal);
    })
}

fn ruta_de(carpeta: &Path, nombre: &str) -> PathBuf {
    carpeta.join(format!("{}.json", nombre_seguro(nombre)))
}

/// Solo letras, números, guion y guion bajo: el resto se vuelve guion bajo.
fn nombre_seguro(nombre: &str) -> String {
    nombre
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn carpeta_de_prueba(etiqueta: &str) -> PathBuf {
        std::env::temp_dir().join(format!("rust_agente_cache_{etiqueta}_{}", std::process::id()))
    }

    #[test]
    fn lo_guardado_se_lee_mientras_este_vigente() {
        let carpeta = carpeta_de_prueba("vigente");
        guardar_en(&carpeta, "dms_Continental", "{\"A\":\"TXT\"}").expect("se puede escribir");
        let leido = leer_en(&carpeta, "dms_Continental", Duration::from_secs(3600));
        assert_eq!(leido.as_deref(), Some("{\"A\":\"TXT\"}"));
        let _ = fs::remove_dir_all(carpeta);
    }

    #[test]
    fn lo_vencido_no_se_lee() {
        let carpeta = carpeta_de_prueba("vencido");
        guardar_en(&carpeta, "claves", "[]").expect("se puede escribir");
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(leer_en(&carpeta, "claves", Duration::from_millis(1)), None);
        let _ = fs::remove_dir_all(carpeta);
    }

    #[test]
    fn lo_que_no_existe_no_se_lee() {
        let carpeta = carpeta_de_prueba("inexistente");
        assert_eq!(leer_en(&carpeta, "nada", Duration::from_secs(3600)), None);
    }

    #[test]
    fn el_nombre_se_limpia_para_usarlo_como_archivo() {
        assert_eq!(nombre_seguro("dms_Chev del Rio/2"), "dms_Chev_del_Rio_2");
    }
}
