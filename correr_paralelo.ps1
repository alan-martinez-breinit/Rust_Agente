<#
.SYNOPSIS
  Corre varios cubos a la vez, uno por proceso, cada uno con TODOS los clientes, y mide cuánto tarda cada uno.

.DESCRIPTION
  Cada cubo es un proceso aparte (CUBOS=<cubo>), así que no comparten estado (las dimensiones del cubo y la compañía del
  cliente son globales dentro de un proceso: dos cubos en el mismo proceso se pisarían).

  OJO con el límite de Artus (120 peticiones por minuto). Si los 10 procesos usaran 120 por minuto cada uno, Artus vería
  1200 por minuto contra los mismos servidores (32 de los 36 clientes están en breinit.bitam.com) y respondería 429 en
  cadena. Por omisión los procesos se REPARTEN el cupo de 120 entre ellos y lo REASIGNAN solos: cada proceso deja una
  marca de vida (ver src/red.rs) y su intervalo es 500 ms × procesos activos. Cuando los cubos chicos terminan, los
  pesados reciben su parte; antes se quedaban a 12 por minuto con el resto del cupo sin usar.
  Con -PeticionesPorMinuto (es por proceso) se vuelve al reparto fijo; revisa que no haya 429 en los logs.

.EXAMPLE
  .\correr_paralelo.ps1                                  # los 10 cubos en paralelo, presupuesto repartido
  .\correr_paralelo.ps1 -Cubos venta-autos,cxc           # solo esos dos
  .\correr_paralelo.ps1 -PeticionesPorMinuto 60          # 60 por minuto en cada proceso
  .\correr_paralelo.ps1 -Cubos cxc -Clientes GOCAR,ADC   # prueba con pocos clientes
#>
param(
    [string[]]$Cubos = @(
        'objetivos-autos', 'objetivos-servicio', 'inventario-autos', 'inventario-refacciones', 'venta-autos',
        'cxc', 'venta-vs-inventario', 'lealtad-predictivo', 'venta-servicio', 'finanzas'
    ),
    [int]$PeticionesPorMinuto = 0,
    [string[]]$Clientes = @(),
    # En cuántos procesos se parte cada cubo (los clientes se reparten uno y uno entre ellos). Los cubos pesados se parten
    # para que ninguno sea el último en terminar; los chicos corren en un solo proceso.
    [hashtable]$Particiones = @{
        'finanzas' = 3; 'venta-servicio' = 3; 'venta-autos' = 3; 'cxc' = 2; 'inventario-refacciones' = 2; 'inventario-autos' = 2
    }
)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Instalado (lo deja Rust_Evaluador_v1.0.1.exe) trae el .exe al lado y no hay nada que compilar.
if (Test-Path (Join-Path $PSScriptRoot 'Cargo.toml')) {
    # Una sola compilación antes de lanzar: así los procesos no pelean por el bloqueo de cargo ni por el .exe.
    cargo build
    if ($LASTEXITCODE -ne 0) { throw 'cargo build falló' }
    $exe = Join-Path $PSScriptRoot 'target\debug\rust_agente.exe'
}
else { $exe = Join-Path $PSScriptRoot 'rust_agente.exe' }

$porMinuto = if ($PeticionesPorMinuto -gt 0) { $PeticionesPorMinuto } else { 0 }
$carpeta = Join-Path $PSScriptRoot ('logs\' + (Get-Date -Format 'yyyy-MM-dd_HHmmss'))
New-Item -ItemType Directory -Force $carpeta | Out-Null

# Las variables de esta terminal que filtran la corrida no deben colarse.
Remove-Item Env:SOLO_CLIENTES -ErrorAction SilentlyContinue
if ($Clientes.Count -gt 0) { $env:SOLO_CLIENTES = ($Clientes -join ',') }
if ($porMinuto -gt 0) { $env:PETICIONES_POR_MINUTO = "$porMinuto" } else { Remove-Item Env:PETICIONES_POR_MINUTO -ErrorAction SilentlyContinue }

Write-Host "Cubos en paralelo: $($Cubos -join ', ') (partidos según -Particiones)"
if ($porMinuto -gt 0) { Write-Host "Peticiones por minuto por proceso: $porMinuto (total máximo: $($porMinuto * $Cubos.Count))" }
else { Write-Host 'Cupo de 240 peticiones por minuto repartido entre los procesos activos (se reasigna al terminar cada cubo)' }
Write-Host "Logs en: $carpeta"

# Clientes del .env, en el mismo orden alfabético en que el agente los recorre.
$todos = if ($Clientes.Count -gt 0) { $Clientes } else {
    Get-Content (Join-Path $PSScriptRoot '.env') | ForEach-Object { if ($_ -match '^\s*CLIENTE_(.+)_API_URL\s*=') { $Matches[1] } } | Sort-Object { $_.ToUpper() }
}

# Evita que Windows suspenda el equipo mientras corre (el 21/12 una suspensión dejó la corrida detenida 3 h 17 min).
# Dura lo que dure este script; al terminar, Windows vuelve a su configuración normal.
Add-Type -Namespace Agente -Name Energia -MemberDefinition '[System.Runtime.InteropServices.DllImport("kernel32.dll")] public static extern uint SetThreadExecutionState(uint estado);'
[void][Agente.Energia]::SetThreadExecutionState([uint32]2147483649)   # ES_CONTINUOUS | ES_SYSTEM_REQUIRED

$inicio = Get-Date
$procesos = @()
foreach ($cubo in $Cubos) {
    $partes = if ($Particiones.ContainsKey($cubo)) { [Math]::Max(1, [int]$Particiones[$cubo]) } else { 1 }
    if ($todos.Count -lt $partes) { $partes = [Math]::Max(1, $todos.Count) }
    for ($k = 0; $k -lt $partes; $k++) {
        $nombre = if ($partes -gt 1) { "$cubo-$($k + 1)" } else { $cubo }
        $env:CUBOS = $cubo
        if ($partes -gt 1) {
            # Reparto uno y uno: el cliente i va a la parte (i mod partes), así los pesados no quedan juntos.
            $lista = @(); for ($i = $k; $i -lt $todos.Count; $i += $partes) { $lista += $todos[$i] }
            $env:SOLO_CLIENTES = ($lista -join ',')
        }
        elseif ($Clientes.Count -gt 0) { $env:SOLO_CLIENTES = ($Clientes -join ',') }
        else { Remove-Item Env:SOLO_CLIENTES -ErrorAction SilentlyContinue }
        $procesos += [pscustomobject]@{
            Cubo    = $nombre
            Proceso = Start-Process -FilePath $exe -WorkingDirectory $PSScriptRoot -NoNewWindow -PassThru `
                -RedirectStandardOutput (Join-Path $carpeta "$nombre.log") -RedirectStandardError (Join-Path $carpeta "$nombre.err.log")
        }
        $null = $procesos[-1].Proceso.Handle   # sin esto PowerShell 5.1 pierde el codigo de salida
    }
}
Remove-Item Env:CUBOS, Env:SOLO_CLIENTES, Env:PETICIONES_POR_MINUTO -ErrorAction SilentlyContinue

$procesos.Proceso | Wait-Process
[void][Agente.Energia]::SetThreadExecutionState([uint32]2147483648)   # ES_CONTINUOUS: se vuelve a permitir la suspensión

Write-Host ''
Write-Host '==================== RESUMEN DE TIEMPOS (en paralelo) ===================='
# El resumen también queda en un archivo: la corrida programada no muestra ventana.
$resumen = @(foreach ($p in $procesos) {
    $duracion = $p.Proceso.ExitTime - $p.Proceso.StartTime
    $log = Join-Path $carpeta "$($p.Cubo).log"
    $errores = (Select-String -Path $log -Pattern 'ERROR \(' -SimpleMatch:$false).Count
    $limitados = (Select-String -Path $log, (Join-Path $carpeta "$($p.Cubo).err.log") -Pattern '429').Count
    '{0,-24} {1}   salida {2}   errores {3}   menciones de 429 {4}' -f $p.Cubo, $duracion.ToString('hh\:mm\:ss'), $p.Proceso.ExitCode, $errores, $limitados
})
$resumen += '{0,-24} {1}' -f 'TOTAL (reloj de pared)', ((Get-Date) - $inicio).ToString('hh\:mm\:ss')
$resumen | Tee-Object -FilePath (Join-Path $carpeta 'resumen.txt')

# Un proceso que terminó mal se ve en el Programador de tareas como corrida fallida.
if ($procesos | Where-Object { $_.Proceso.ExitCode -ne 0 }) { exit 1 }
