<#
.SYNOPSIS
  Corre varios cubos a la vez, uno por proceso, cada uno con TODOS los clientes, y mide cuánto tarda cada uno.

.DESCRIPTION
  Cada cubo es un proceso aparte (CUBOS=<cubo>), así que no comparten estado (las dimensiones del cubo y la compañía del
  cliente son globales dentro de un proceso: dos cubos en el mismo proceso se pisarían).

  OJO con el límite de Artus (120 peticiones por minuto). Cada proceso tiene su propio limitador. Si los 10 procesos usaran
  120 por minuto, Artus vería 1200 por minuto contra los mismos servidores (32 de los 36 clientes están en
  breinit.bitam.com) y respondería 429 en cadena. Por eso, por omisión el presupuesto de 120 se REPARTE entre los cubos
  (120 / número de cubos por proceso): en total no se pasa del límite, y todos los cubos avanzan a la vez.
  Si Artus aguanta más, súbelo con -PeticionesPorMinuto (es por proceso) y revisa que no haya 429 en los logs.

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
    [string[]]$Clientes = @()
)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Una sola compilación antes de lanzar: así los procesos no pelean por el bloqueo de cargo ni por el .exe.
cargo build
if ($LASTEXITCODE -ne 0) { throw 'cargo build falló' }
$exe = Join-Path $PSScriptRoot 'target\debug\rust_agente.exe'

$porMinuto = if ($PeticionesPorMinuto -gt 0) { $PeticionesPorMinuto } else { [Math]::Max(1, [int][Math]::Floor(120 / $Cubos.Count)) }
$carpeta = Join-Path $PSScriptRoot ('logs\' + (Get-Date -Format 'yyyy-MM-dd_HHmmss'))
New-Item -ItemType Directory -Force $carpeta | Out-Null

# Las variables de esta terminal que filtran la corrida no deben colarse.
Remove-Item Env:SOLO_CLIENTES -ErrorAction SilentlyContinue
if ($Clientes.Count -gt 0) { $env:SOLO_CLIENTES = ($Clientes -join ',') }
$env:PETICIONES_POR_MINUTO = "$porMinuto"

Write-Host "Cubos en paralelo: $($Cubos -join ', ')"
Write-Host "Peticiones por minuto por proceso: $porMinuto (total máximo: $($porMinuto * $Cubos.Count))"
Write-Host "Logs en: $carpeta"

$inicio = Get-Date
$procesos = @()
foreach ($cubo in $Cubos) {
    $env:CUBOS = $cubo
    $procesos += [pscustomobject]@{
        Cubo    = $cubo
        Proceso = Start-Process -FilePath $exe -WorkingDirectory $PSScriptRoot -NoNewWindow -PassThru `
            -RedirectStandardOutput (Join-Path $carpeta "$cubo.log") -RedirectStandardError (Join-Path $carpeta "$cubo.err.log")
    }
}
Remove-Item Env:CUBOS, Env:SOLO_CLIENTES, Env:PETICIONES_POR_MINUTO -ErrorAction SilentlyContinue

$procesos.Proceso | Wait-Process

Write-Host ''
Write-Host '==================== RESUMEN DE TIEMPOS (en paralelo) ===================='
foreach ($p in $procesos) {
    $duracion = $p.Proceso.ExitTime - $p.Proceso.StartTime
    $log = Join-Path $carpeta "$($p.Cubo).log"
    $errores = (Select-String -Path $log -Pattern 'ERROR \(' -SimpleMatch:$false).Count
    $limitados = (Select-String -Path $log, (Join-Path $carpeta "$($p.Cubo).err.log") -Pattern '429').Count
    '{0,-24} {1}   salida {2}   errores {3}   menciones de 429 {4}' -f $p.Cubo, $duracion.ToString('hh\:mm\:ss'), $p.Proceso.ExitCode, $errores, $limitados
}
Write-Host ('{0,-24} {1}' -f 'TOTAL (reloj de pared)', ((Get-Date) - $inicio).ToString('hh\:mm\:ss'))
