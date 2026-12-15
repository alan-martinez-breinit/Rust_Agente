//! Base ancha de la corrida: una sola extracción del periodo con TODAS las dimensiones (y los indicadores) que
//! usan los criterios de un cubo, guardada en una tabla del almacén temporal (SQLite). Los criterios ya no consultan
//! Artus: piden «las dimensiones X, Y y Z sumando tal indicador» y salen de aquí con un `GROUP BY`.
//!
//! La tabla `base` tiene una columna de texto por dimensión (`v0`, `v1`…) y una de número por indicador (`i0`, `i1`…).
//! Vive en el mismo archivo del almacén temporal, que se borra al terminar el cliente.

use std::path::Path;

use chrono::NaiveDate;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, params_from_iter};

use crate::lectura::Fila;

pub struct BaseAncha {
    conexion: Connection,
    pub clave_del_cubo: i64,
    pub desde: NaiveDate,
    pub hasta: NaiveDate,
    /// Dimensiones tal como las tiene el cubo (slugs), en el orden de las columnas.
    pub dimensiones: Vec<String>,
    pub indicadores: Vec<String>,
    /// `false` si Artus no pudo entregar alguna parte completa.
    pub completa: bool,
    pub filas: usize,
}

impl BaseAncha {
    /// Crea la tabla en el archivo SQLite de `ruta` y guarda ahí todas las filas.
    #[allow(clippy::too_many_arguments)]
    pub fn crear(
        ruta: &Path,
        clave_del_cubo: i64,
        dimensiones: &[String],
        indicadores: &[String],
        desde: NaiveDate,
        hasta: NaiveDate,
        filas: &[Fila],
        completa: bool,
    ) -> Result<Self, String> {
        let mut conexion = Connection::open(ruta).map_err(|e| format!("no se pudo abrir la BD temporal: {e}"))?;
        let _ = conexion.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=OFF;");
        let columnas: Vec<String> = (0..dimensiones.len())
            .map(|i| format!("v{i} TEXT"))
            .chain((0..indicadores.len()).map(|i| format!("i{i} REAL")))
            .collect();
        conexion
            .execute_batch(&format!("DROP TABLE IF EXISTS base; CREATE TABLE base ({});", columnas.join(", ")))
            .map_err(|e| format!("no se pudo crear la tabla base: {e}"))?;

        let marcas = vec!["?"; dimensiones.len() + indicadores.len()].join(",");
        let transaccion = conexion.transaction().map_err(|e| format!("no se pudo abrir la transacción: {e}"))?;
        {
            let mut insertar = transaccion
                .prepare(&format!("INSERT INTO base VALUES ({marcas})"))
                .map_err(|e| format!("no se pudo preparar la inserción: {e}"))?;
            for fila in filas {
                let mut valores: Vec<Sql> = fila
                    .valores
                    .iter()
                    .map(|v| v.as_ref().map_or(Sql::Null, |t| Sql::Text(t.clone())))
                    .collect();
                valores.push(Sql::Real(fila.unidades));
                valores.extend(fila.mas.iter().map(|x| Sql::Real(*x)));
                insertar
                    .execute(params_from_iter(valores))
                    .map_err(|e| format!("no se pudo guardar una fila en la base: {e}"))?;
            }
        }
        transaccion.commit().map_err(|e| format!("no se pudo cerrar la transacción: {e}"))?;

        Ok(Self {
            conexion,
            clave_del_cubo,
            desde,
            hasta,
            dimensiones: dimensiones.to_vec(),
            indicadores: indicadores.to_vec(),
            completa,
            filas: filas.len(),
        })
    }

    /// Lo que pide un criterio: las `dimensiones` (en ese orden) sumando `indicador`, solo con las filas cuyas
    /// dimensiones de `filtros` valgan alguno de sus valores (sin distinguir mayúsculas). `None` si la base no trae alguna dimensión o el indicador.
    pub fn proyectar(&self, dimensiones: &[String], indicador: &str, filtros: &[(String, Vec<String>)]) -> Option<Vec<Fila>> {
        let posicion = |slug: &String| self.dimensiones.iter().position(|d| d == slug);
        let columnas: Vec<usize> = dimensiones.iter().map(posicion).collect::<Option<_>>()?;
        let columna_indicador = self.indicadores.iter().position(|i| i == indicador)?;

        let mut condiciones: Vec<String> = Vec::new();
        let mut parametros: Vec<Sql> = Vec::new();
        for (dimension, valores) in filtros {
            let p = posicion(dimension)?;
            // Sin distinguir mayúsculas: cada cliente escribe distinto el valor («REFACCION», «Refaccion», «Mano Obra»).
            condiciones.push(format!("v{p} COLLATE NOCASE IN ({})", vec!["?"; valores.len().max(1)].join(",")));
            if valores.is_empty() {
                parametros.push(Sql::Null);
            }
            parametros.extend(valores.iter().map(|v| Sql::Text(v.clone())));
        }
        let lista: Vec<String> = columnas.iter().map(|p| format!("v{p}")).collect();
        let donde = if condiciones.is_empty() { String::new() } else { format!(" WHERE {}", condiciones.join(" AND ")) };
        let consulta = format!(
            "SELECT {}, SUM(i{columna_indicador}) FROM base{donde} GROUP BY {} ORDER BY {}",
            lista.join(", "),
            lista.join(", "),
            lista.join(", ")
        );
        let mut preparada = self.conexion.prepare(&consulta).ok()?;
        let n = columnas.len();
        let filas = preparada
            .query_map(params_from_iter(parametros), |fila| {
                let mut valores = Vec::with_capacity(n);
                for i in 0..n {
                    valores.push(fila.get::<_, Option<String>>(i)?);
                }
                let unidades: Option<f64> = fila.get(n)?;
                Ok(Fila { valores, unidades: unidades.unwrap_or(0.0), mas: Vec::new() })
            })
            .ok()?
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        Some(filas)
    }
}
