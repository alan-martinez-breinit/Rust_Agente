//! Almacén temporal en SQLite para una corrida de evaluación.
//!
//! La extracción consulta Artus una sola vez por dataset y guarda aquí los
//! resultados. Los criterios leen desde este almacén (sin volver a la API).
//! Al terminar la evaluación el archivo se elimina.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetFilas {
    pub filas: Vec<Vec<Option<String>>>,
    pub completa: bool,
}

/// Fila de formato (observación) almacenada como JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetJson {
    pub json: String,
    pub completa: bool,
    pub extra: Option<String>,
}

pub struct AlmacenTemporal {
    conexion: Option<Connection>,
    ruta: PathBuf,
}

impl AlmacenTemporal {
    /// Crea un almacén temporal nuevo para el cliente/cubo indicado.
    pub fn crear(cliente: &str, cubo: &str) -> Result<Self, String> {
        // En la carpeta `temp/` del proyecto (junto a `cache/`): ahí se ve y se limpia fácil.
        let carpeta = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")).join("temp");
        fs::create_dir_all(&carpeta).map_err(|e| format!("no se pudo crear carpeta temporal: {e}"))?;
        let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let nombre = format!("{}_{}_{}_{}.sqlite", limpiar(cliente), limpiar(cubo), std::process::id(), ts);
        let ruta = carpeta.join(nombre);
        let conexion = Connection::open(&ruta).map_err(|e| format!("no se pudo crear BD temporal: {e}"))?;
        conexion
            .execute_batch(
                "PRAGMA journal_mode=WAL;
                 CREATE TABLE IF NOT EXISTS datasets (
                    nombre TEXT PRIMARY KEY,
                    filas_json TEXT NOT NULL,
                    completa INTEGER NOT NULL,
                    extra TEXT
                 );
                 CREATE TABLE IF NOT EXISTS meta (
                    clave TEXT PRIMARY KEY,
                    valor TEXT NOT NULL
                 );",
            )
            .map_err(|e| format!("no se pudo inicializar BD temporal: {e}"))?;
        Ok(Self { conexion: Some(conexion), ruta })
    }

    fn conn(&self) -> &Connection {
        self.conexion.as_ref().expect("BD temporal ya cerrada")
    }

    pub fn ruta(&self) -> &Path {
        &self.ruta
    }

    pub fn guardar_meta(&self, clave: &str, valor: &str) -> Result<(), String> {
        self.conn()
            .execute(
                "INSERT OR REPLACE INTO meta (clave, valor) VALUES (?1, ?2)",
                params![clave, valor],
            )
            .map_err(|e| format!("no se pudo guardar meta {clave}: {e}"))?;
        Ok(())
    }

    pub fn guardar_filas(&self, nombre: &str, dataset: &DatasetFilas) -> Result<(), String> {
        let json = serde_json::to_string(&dataset.filas).map_err(|e| format!("no se pudo serializar {nombre}: {e}"))?;
        self.conn()
            .execute(
                "INSERT OR REPLACE INTO datasets (nombre, filas_json, completa, extra) VALUES (?1, ?2, ?3, NULL)",
                params![nombre, json, if dataset.completa { 1i64 } else { 0i64 }],
            )
            .map_err(|e| format!("no se pudo guardar dataset {nombre}: {e}"))?;
        Ok(())
    }

    pub fn leer_filas(&self, nombre: &str) -> Result<DatasetFilas, String> {
        let mut stmt = self
            .conn()
            .prepare("SELECT filas_json, completa FROM datasets WHERE nombre = ?1")
            .map_err(|e| format!("no se pudo leer dataset {nombre}: {e}"))?;
        let mut rows = stmt
            .query(params![nombre])
            .map_err(|e| format!("no se pudo consultar dataset {nombre}: {e}"))?;
        let Some(row) = rows.next().map_err(|e| format!("no se pudo leer fila {nombre}: {e}"))? else {
            return Err(format!("dataset temporal no encontrado: {nombre}"));
        };
        let json: String = row.get(0).map_err(|e| format!("columna inválida {nombre}: {e}"))?;
        let completa_i: i64 = row.get(1).map_err(|e| format!("columna inválida {nombre}: {e}"))?;
        let filas: Vec<Vec<Option<String>>> =
            serde_json::from_str(&json).map_err(|e| format!("no se pudo deserializar {nombre}: {e}"))?;
        Ok(DatasetFilas { filas, completa: completa_i != 0 })
    }

    pub fn guardar_json(&self, nombre: &str, json: &str, completa: bool, extra: Option<&str>) -> Result<(), String> {
        self.conn()
            .execute(
                "INSERT OR REPLACE INTO datasets (nombre, filas_json, completa, extra) VALUES (?1, ?2, ?3, ?4)",
                params![nombre, json, if completa { 1i64 } else { 0i64 }, extra],
            )
            .map_err(|e| format!("no se pudo guardar dataset {nombre}: {e}"))?;
        Ok(())
    }

    pub fn leer_json(&self, nombre: &str) -> Result<DatasetJson, String> {
        let mut stmt = self
            .conn()
            .prepare("SELECT filas_json, completa, extra FROM datasets WHERE nombre = ?1")
            .map_err(|e| format!("no se pudo leer dataset {nombre}: {e}"))?;
        let mut rows = stmt
            .query(params![nombre])
            .map_err(|e| format!("no se pudo consultar dataset {nombre}: {e}"))?;
        let Some(row) = rows.next().map_err(|e| format!("no se pudo leer fila {nombre}: {e}"))? else {
            return Err(format!("dataset temporal no encontrado: {nombre}"));
        };
        let json: String = row.get(0).map_err(|e| format!("columna inválida {nombre}: {e}"))?;
        let completa_i: i64 = row.get(1).map_err(|e| format!("columna inválida {nombre}: {e}"))?;
        let extra: Option<String> = row.get(2).map_err(|e| format!("columna inválida {nombre}: {e}"))?;
        Ok(DatasetJson { json, completa: completa_i != 0, extra })
    }

    /// Elimina el archivo temporal. Se llama también en Drop.
    pub fn borrar(mut self) -> Result<(), String> {
        crate::lectura::desactivar_base();
        let ruta = self.ruta.clone();
        self.conexion.take(); // cierra conexión
        borrar_archivo(&ruta)
    }
}

impl Drop for AlmacenTemporal {
    fn drop(&mut self) {
        // La base ancha (misma BD) tiene su propia conexión: se cierra primero o Windows no deja borrar el archivo.
        crate::lectura::desactivar_base();
        let ruta = self.ruta.clone();
        self.conexion.take(); // cierra conexión antes de borrar
        let _ = fs::remove_file(&ruta);
        let _ = fs::remove_file(ruta.with_extension("sqlite-wal"));
        let _ = fs::remove_file(ruta.with_extension("sqlite-shm"));
    }
}

fn borrar_archivo(ruta: &Path) -> Result<(), String> {
    if ruta.exists() {
        fs::remove_file(ruta).map_err(|e| format!("no se pudo borrar BD temporal {}: {e}", ruta.display()))?;
    }
    let _ = fs::remove_file(ruta.with_extension("sqlite-wal"));
    let _ = fs::remove_file(ruta.with_extension("sqlite-shm"));
    Ok(())
}

fn limpiar(nombre: &str) -> String {
    nombre
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

/// Mide el tiempo de un bloque y devuelve (resultado, ms).
pub fn medir<T, F: FnOnce() -> T>(f: F) -> (T, u128) {
    let inicio = Instant::now();
    let r = f();
    (r, inicio.elapsed().as_millis())
}
