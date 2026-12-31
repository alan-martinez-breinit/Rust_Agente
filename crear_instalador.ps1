# Compila el agente y arma dist\RustAgente_Portable\: el instalador (lleva dentro el agente y correr_paralelo.ps1),
# el .env y el LEEME. La carpeta sirve para instalar aqui o en otro equipo.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# El instalador se llama Rust_Evaluador_v<version>.exe, con la version de Cargo.toml.
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value

# Con la biblioteca de C dentro del .exe: no hay que instalar nada en el equipo destino.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'no compilo el agente' }
cargo build --release --manifest-path instalador\Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'no compilo el instalador' }
Remove-Item Env:RUSTFLAGS

$portable = 'dist\RustAgente_Portable'
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item instalador\target\release\instalar_agente.exe "$portable\Rust_Evaluador_v$version.exe" -Force
Copy-Item instalador\LEEME.txt $portable -Force
if (Test-Path .env) {
    Copy-Item .env $portable -Force
    Write-Host "Listo (LLEVA LAS CONTRASENAS del .env): $(Join-Path $PSScriptRoot $portable)"
}
else { Write-Warning "Listo sin .env: ponlo en $(Join-Path $PSScriptRoot $portable) antes de instalar." }
