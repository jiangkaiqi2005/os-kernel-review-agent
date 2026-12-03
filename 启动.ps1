$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location -LiteralPath $projectRoot
if (!(Test-Path -LiteralPath '.env') -and (Test-Path -LiteralPath '.env.example')) {
    Copy-Item -LiteralPath '.env.example' -Destination '.env'
}
$binary = Join-Path $projectRoot 'bin/os-kernel-review-agent-updated.exe'
if (!(Test-Path -LiteralPath $binary)) {
    $binary = Join-Path $projectRoot 'bin/os-kernel-review-agent.exe'
}
if (Test-Path -LiteralPath $binary) {
    & $binary
} else {
    $cachedCargo = Join-Path $projectRoot 'tools/.cache/cargo-diagnostic'
    if (Test-Path -LiteralPath $cachedCargo) { $env:CARGO_HOME = $cachedCargo }
    cargo run --locked
}
