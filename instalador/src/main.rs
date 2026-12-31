//! Instalador del agente: al dar doble clic copia el agente a `%LOCALAPPDATA%\RustAgente`, programa en el
//! Programador de tareas de Windows la corrida diaria de las 7:00 y deja Claude Code conectado.
//!
//! Lleva dentro el agente y `correr_paralelo.ps1`; el `.env` (credenciales) NO va dentro: se copia del archivo que esté
//! junto al instalador o en la carpeta de arriba.
//!
//! Opciones: `--desinstalar`, `--destino <carpeta>`, `--tarea <nombre>`, `--sin-tarea`, `--sin-claude`,
//! `--sin-pausa` (no pregunta nada: tampoco instala Claude Code ni abre el inicio de sesión).

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../src/redaccion/claude_cli.rs"]
mod claude_cli;

const AGENTE: &[u8] = include_bytes!("../../target/release/rust_agente.exe");
const LANZADOR: &[u8] = include_bytes!("../../correr_paralelo.ps1");

const TAREA: &str = "Agente_Rust_Evaluacion_de_Cargas";
const HORA: &str = "07:00";
const INSTALAR_CLAUDE: &str = "irm https://claude.ai/install.ps1 | iex";

/// Crea (o reemplaza) la tarea. Los datos llegan por variables de entorno para no pelear con las comillas.
/// Corre con la sesión del usuario (sin guardar contraseña ni pedir administrador), que es donde está Claude Code.
const REGISTRAR: &str = r#"
$ErrorActionPreference = 'Stop'
$accion = New-ScheduledTaskAction -Execute 'powershell.exe' -WorkingDirectory $env:AG_DESTINO `
    -Argument ('-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "{0}"' -f (Join-Path $env:AG_DESTINO 'correr_paralelo.ps1'))
$disparador = New-ScheduledTaskTrigger -Daily -At $env:AG_HORA
$ajustes = New-ScheduledTaskSettingsSet -StartWhenAvailable -WakeToRun -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
    -MultipleInstances IgnoreNew -ExecutionTimeLimit (New-TimeSpan -Hours 6)
$usuario = [System.Security.Principal.WindowsIdentity]::GetCurrent().Name
$quien = New-ScheduledTaskPrincipal -UserId $usuario -LogonType Interactive -RunLevel Limited
Register-ScheduledTask -TaskName $env:AG_TAREA -Action $accion -Trigger $disparador -Settings $ajustes -Principal $quien `
    -Description "Agente Rust: evalua las cargas de los cubos de Artus y las envia al backend DCA. Corre diario." -Force | Out-Null
(Get-ScheduledTaskInfo -TaskName $env:AG_TAREA).NextRunTime.ToString('dd/MM/yyyy HH:mm')
"#;

const QUITAR: &str = r#"
$ErrorActionPreference = 'Stop'
if (Get-ScheduledTask -TaskName $env:AG_TAREA -ErrorAction SilentlyContinue) {
    Unregister-ScheduledTask -TaskName $env:AG_TAREA -Confirm:$false
    'quitada'
} else { 'no existia' }
"#;

struct Opciones {
    desinstalar: bool,
    sin_tarea: bool,
    sin_claude: bool,
    sin_pausa: bool,
    destino: Option<PathBuf>,
    tarea: String,
}

fn leer_opciones(mut args: impl Iterator<Item = String>) -> Result<Opciones, String> {
    let mut opciones = Opciones { desinstalar: false, sin_tarea: false, sin_claude: false, sin_pausa: false, destino: None, tarea: TAREA.to_string() };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--desinstalar" => opciones.desinstalar = true,
            "--sin-tarea" => opciones.sin_tarea = true,
            "--sin-claude" => opciones.sin_claude = true,
            "--sin-pausa" => opciones.sin_pausa = true,
            "--destino" => opciones.destino = Some(args.next().ok_or("falta la carpeta después de --destino")?.into()),
            "--tarea" => opciones.tarea = args.next().ok_or("falta el nombre después de --tarea")?,
            otra => return Err(format!("opción desconocida: {otra}")),
        }
    }
    Ok(opciones)
}

fn powershell(guion: &str, variables: &[(&str, &str)]) -> Result<String, String> {
    let salida = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", guion])
        .envs(variables.iter().copied())
        .output()
        .map_err(|error| format!("no se pudo ejecutar PowerShell: {error}"))?;
    if salida.status.success() {
        Ok(String::from_utf8_lossy(&salida.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&salida.stderr).trim().to_string())
    }
}

/// El `.env` junto al instalador o, si no, en la carpeta de arriba (caso `dist\` dentro del proyecto).
fn buscar_env(carpeta_del_instalador: &Path) -> Option<PathBuf> {
    carpeta_del_instalador.ancestors().take(2).map(|carpeta| carpeta.join(".env")).find(|ruta| ruta.is_file())
}

fn escribir(ruta: &Path, contenido: &[u8]) -> Result<(), String> {
    fs::write(ruta, contenido)
        .map_err(|error| format!("no se pudo escribir {}: {error} (¿hay una corrida en curso?)", ruta.display()))
}

fn instalar(opciones: &Opciones, destino: &Path) -> Result<(), String> {
    let yo = env::current_exe().map_err(|error| error.to_string())?;
    let origen = yo.parent().ok_or("no se encontró la carpeta del instalador")?;
    fs::create_dir_all(destino).map_err(|error| format!("no se pudo crear {}: {error}", destino.display()))?;

    let env_instalado = destino.join(".env");
    match buscar_env(origen) {
        Some(ruta) => {
            fs::copy(&ruta, &env_instalado).map_err(|error| format!("no se pudo copiar el .env: {error}"))?;
            println!("Credenciales copiadas de {}", ruta.display());
        }
        None if env_instalado.is_file() => println!("Se conserva el .env ya instalado."),
        None => return Err(format!("falta el archivo .env: ponlo en {} y vuelve a dar doble clic", origen.display())),
    }
    escribir(&destino.join("rust_agente.exe"), AGENTE)?;
    // Con marca UTF-8 para que PowerShell 5.1 lea bien los acentos en cualquier equipo.
    let marca: &[u8] = if LANZADOR.starts_with(b"\xEF\xBB\xBF") { b"" } else { b"\xEF\xBB\xBF" };
    escribir(&destino.join("correr_paralelo.ps1"), &[marca, LANZADOR].concat())?;
    println!("Agente instalado en {}", destino.display());

    if !opciones.sin_tarea {
        programar(opciones, destino)?;
    }
    // Después de programar: si cierran la ventana durante el inicio de sesión, la tarea ya quedó.
    if !opciones.sin_claude {
        match conectar_claude(destino, !opciones.sin_pausa) {
            Ok(ruta) => println!("\nClaude Code conectado ({}).", ruta.display()),
            Err(motivo) => println!(
                "\nAVISO: Claude Code no quedó conectado: {motivo}.\nEl agente corre igual, pero las notas salen con el texto fijo. Vuelve a dar doble clic para reintentar."
            ),
        }
    }
    Ok(())
}

fn programar(opciones: &Opciones, destino: &Path) -> Result<(), String> {
    let destino = destino.to_str().ok_or("la carpeta de destino tiene caracteres no válidos")?;
    let proxima = powershell(REGISTRAR, &[("AG_DESTINO", destino), ("AG_TAREA", &opciones.tarea), ("AG_HORA", HORA)])?;
    println!("\nListo: corre todos los días a las {HORA}. Próxima ejecución: {proxima}");
    println!("La computadora debe estar encendida y con tu sesión iniciada (puede estar bloqueada).");
    println!("Si a las {HORA} estaba apagada, corre en cuanto vuelvas a entrar.");
    println!("Resultados: {destino}\\evaluaciones · registros: {destino}\\logs");
    Ok(())
}

fn preguntar_si(pregunta: &str) -> bool {
    print!("{pregunta} [S/n] ");
    let _ = io::stdout().flush();
    let mut respuesta = String::new();
    match io::stdin().read_line(&mut respuesta) {
        Ok(0) | Err(_) => false,
        Ok(_) => !respuesta.trim().to_lowercase().starts_with('n'),
    }
}

fn tiene_sesion(claude: &Path) -> bool {
    Command::new(claude).args(["auth", "status"]).output().is_ok_and(|salida| salida.status.success())
}

/// Deja Claude Code listo para la corrida: lo instala si falta, pide iniciar sesión y hace una llamada de prueba
/// igual a la del agente.
fn conectar_claude(destino: &Path, interactivo: bool) -> Result<PathBuf, String> {
    println!("\nComprobando Claude Code...");
    let claude = match claude_cli::buscar_claude() {
        Some(ruta) => ruta,
        None => {
            if !interactivo || !preguntar_si("No encontré Claude Code. ¿Instalarlo ahora con el instalador oficial de Anthropic?") {
                return Err("no está instalado".to_string());
            }
            Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", INSTALAR_CLAUDE])
                .status()
                .map_err(|error| format!("no se pudo ejecutar PowerShell: {error}"))?;
            claude_cli::buscar_claude().ok_or("la instalación no terminó (revisa la conexión a internet)")?
        }
    };
    if !tiene_sesion(&claude) {
        if !interactivo {
            return Err("no hay sesión iniciada".to_string());
        }
        println!("Falta iniciar sesión: se abrirá el navegador; entra con tu cuenta y regresa a esta ventana.");
        let _ = Command::new(&claude).args(["auth", "login"]).status();
        if !tiene_sesion(&claude) {
            return Err("no se completó el inicio de sesión".to_string());
        }
    }
    println!("Haciendo una llamada de prueba...");
    let salida = Command::new(&claude)
        .current_dir(destino)
        .args(["-p", "Responde solo: OK", "--model", claude_cli::MODELO, "--effort", claude_cli::ESFUERZO])
        .args(["--output-format", "json", "--no-session-persistence", "--tools", ""])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| format!("no se pudo ejecutar {}: {error}", claude.display()))?;
    let texto = String::from_utf8_lossy(&salida.stdout);
    if salida.status.success() && texto.contains("\"is_error\":false") {
        Ok(claude)
    } else {
        let detalle: String = format!("{texto}{}", String::from_utf8_lossy(&salida.stderr)).trim().chars().take(300).collect();
        Err(format!("la llamada de prueba falló: {detalle}"))
    }
}

fn desinstalar(opciones: &Opciones, destino: &Path) -> Result<(), String> {
    let estado = powershell(QUITAR, &[("AG_TAREA", &opciones.tarea)])?;
    println!("Tarea «{}»: {estado}.", opciones.tarea);
    println!("Los archivos (resultados, registros y .env) siguen en {}; bórralos a mano si ya no los quieres.", destino.display());
    Ok(())
}

fn main() {
    println!("Rust_Evaluador v{} - instalador", env!("CARGO_PKG_VERSION"));
    let (resultado, sin_pausa) = match leer_opciones(env::args().skip(1)) {
        Ok(opciones) => {
            let destino = opciones
                .destino
                .clone()
                .or_else(|| env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join("RustAgente")));
            let resultado = match destino {
                Some(destino) if opciones.desinstalar => desinstalar(&opciones, &destino),
                Some(destino) => instalar(&opciones, &destino),
                None => Err("no existe la variable LOCALAPPDATA".to_string()),
            };
            (resultado, opciones.sin_pausa)
        }
        Err(error) => (Err(error), false),
    };
    let codigo = match resultado {
        Ok(()) => 0,
        Err(error) => {
            println!("\nERROR: {error}");
            1
        }
    };
    if !sin_pausa {
        print!("\nPresiona Enter para cerrar...");
        let _ = io::stdout().flush();
        let _ = io::stdin().read_line(&mut String::new());
    }
    std::process::exit(codigo);
}
