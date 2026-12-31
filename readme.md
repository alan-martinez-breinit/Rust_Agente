# Rust Agente

Evaluador de tareas en Rust. Por ahora evalúa el criterio **«Información actualizada»** del cubo **Venta Autos** para cada cliente de Artus.

## Configuración

Copia `.env.example` a `.env` y completa los valores. El `.env` no se versiona.

- `BACKEND_URL`, `BACKEND_EMAIL`, `BACKEND_PASSWORD`: acceso al backend DCA, para saber el DMS de cada servidor y para **enviar las evaluaciones** (`POST /api/load-evaluations/agent`). El usuario debe ser administrador o superadministrador.
- `ENVIAR_EVALUACIONES=no` (opcional): no envía al backend, solo guarda el JSON. Por omisión envía.
- `CLIENTE_<ID>_API_URL`, `CLIENTE_<ID>_CLIENT_ID`, `CLIENTE_<ID>_CLIENT_SECRET`: un bloque por cliente de Artus.

## Ejecutar

Todos los clientes:

```powershell
cargo run
```

Solo algunos clientes:

```powershell
$env:SOLO_CLIENTES="CONTINENTAL"; cargo run
```

## Instalador (corrida diaria a las 7:00)

```powershell
.\crear_instalador.ps1
```

Genera la carpeta `dist\RustAgente_Portable\` (`Rust_Evaluador_v1.0.1.exe`, `.env` y `LEEME.txt`), que sirve para instalar en este equipo o en otro. La carpeta **contiene las contraseñas**: compártela solo por un medio seguro.

Al dar doble clic el instalador copia el agente a `%LOCALAPPDATA%\RustAgente`, crea en el Programador de tareas «Agente_Rust_Evaluacion_de_Cargas» (los 10 cubos en paralelo a las 7:00) y conecta Claude Code: si falta pregunta si lo instala, si no hay sesión abre el inicio de sesión, y hace una llamada de prueba.

- El `.exe` no lleva credenciales: copia el `.env` que esté junto a él o en la carpeta de arriba.
- Instálalo en un solo equipo: en dos, las evaluaciones se envían dos veces.
- El equipo debe estar encendido y con la sesión iniciada; si a las 7:00 estaba apagado, corre en cuanto se vuelva a entrar.
- Las notas se redactan con el Claude Code del usuario (instalación nativa, PATH, npm o winget; `CLAUDE_EJECUTABLE` fuerza otra ruta); si falla, quedan los textos fijos.
- Resultados y registros quedan en `%LOCALAPPDATA%\RustAgente` (`evaluaciones\`, `logs\<fecha>\resumen.txt`).
- Después de cambiar el código o el `.env`, vuelve a generar el instalador y a darle doble clic.
- Quitar la tarea: `Rust_Evaluador_v1.0.1.exe --desinstalar`.

## Resultado

Cada cliente genera un archivo JSON en `evaluaciones/venta autos/informacion actualizada/<CLIENTE>.json`. Esa carpeta no se versiona.

La calificación es proporcional: cada servidor vale 10 si está al día y 5 si no. El DMS es el promedio de sus servidores y el cubo es el promedio de sus DMS.

Más detalle de los procesos en [documentation.md](documentation.md).

## Rendimiento

Para no saturar los servidores cuando corra con todos los clientes:

- Hay una pausa entre peticiones seguidas (`PAUSA_ENTRE_PETICIONES_MS`, por omisión 150 ms).
- El DMS de cada servidor se guarda en `cache/` por 7 días y las claves de Clientes por 24 horas. `SIN_CACHE=si` los ignora. La carpeta `cache/` no se versiona.
- Los criterios leen el mes completo y solo parten por día si Artus corta la consulta en 5000 filas. Homologación y nulos comparten una lectura.
