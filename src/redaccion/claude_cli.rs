//! Dónde está Claude Code en el equipo y con qué modelo se le llama. Solo usa la biblioteca estándar porque el
//! instalador (`instalador/`) incluye este mismo archivo para comprobar la conexión igual que la hará el agente.

use std::env;
use std::path::{Path, PathBuf};

/// Modelo con el que se redactan las notas en cada corrida.
pub const MODELO: &str = "claude-haiku-5-5";
/// Nivel de esfuerzo con el que se redactan las notas.
pub const ESFUERZO: &str = "medium";

/// Busca `claude.exe` en este equipo: instalación nativa, PATH, npm y winget.
pub fn buscar_claude() -> Option<PathBuf> {
    buscar_con(|clave| env::var_os(clave).map(PathBuf::from), |ruta| ruta.is_file())
}

/// Solo sirve el `.exe`: el `claude.cmd` de npm no admite un prompt de varias líneas como argumento.
fn buscar_con(variable: impl Fn(&str) -> Option<PathBuf>, existe: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    const DE_NPM: &str = "node_modules/@anthropic-ai/claude-code/bin/claude.exe";
    let mut candidatas = Vec::new();
    if let Some(casa) = variable("USERPROFILE") {
        candidatas.push(casa.join(".local/bin/claude.exe"));
    }
    if let Some(path) = variable("PATH") {
        for carpeta in env::split_paths(&path) {
            candidatas.push(carpeta.join("claude.exe"));
            candidatas.push(carpeta.join(DE_NPM));
        }
    }
    if let Some(roaming) = variable("APPDATA") {
        candidatas.push(roaming.join("npm").join(DE_NPM));
    }
    if let Some(local) = variable("LOCALAPPDATA") {
        candidatas.push(local.join("Microsoft/WinGet/Links/claude.exe"));
    }
    // Recomponer la ruta deja las barras de Windows en los mensajes.
    candidatas.into_iter().find(|ruta| existe(ruta)).map(|ruta| ruta.components().collect())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn equipo(clave: &str) -> Option<PathBuf> {
        match clave {
            "USERPROFILE" => Some("casa".into()),
            "PATH" => Some("herramientas".into()),
            "APPDATA" => Some("roaming".into()),
            _ => None,
        }
    }

    #[test]
    fn la_instalacion_nativa_gana_aunque_haya_otra_en_el_path() {
        assert_eq!(buscar_con(equipo, |_| true), Some(Path::new("casa").join(".local/bin/claude.exe")));
    }

    #[test]
    fn sin_la_nativa_encuentra_la_de_npm() {
        let encontrada = buscar_con(equipo, |ruta| ruta.starts_with("roaming"));
        assert!(encontrada.is_some_and(|ruta| ruta.ends_with("claude.exe")));
    }

    #[test]
    fn sin_claude_no_devuelve_nada() {
        assert_eq!(buscar_con(equipo, |_| false), None);
    }
}
