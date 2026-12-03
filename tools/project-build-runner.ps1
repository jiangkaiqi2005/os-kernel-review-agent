param([Parameter(Mandatory=$true)][string]$ProjectRoot)

# Trusted deployment helper. Configure its absolute path in PROJECT_BUILD_RUNNER.
# Docker provides the isolation boundary: no network, capped CPU/memory/processes,
# dropped capabilities, and a 45-second server-side timeout.
$ErrorActionPreference = 'Stop'
if (-not (Test-Path -LiteralPath $ProjectRoot -PathType Container)) { throw 'Project directory does not exist.' }
$resolved = (Resolve-Path -LiteralPath $ProjectRoot).Path
docker version --format '{{.Server.Version}}' | Out-Null
docker run --rm --network none --memory 768m --cpus 1.0 --pids-limit 128 --cap-drop ALL --security-opt no-new-privileges `
  --mount "type=bind,src=$resolved,dst=/work" --workdir /work gcc:13 `
  sh -lc 'umask 077; make -j1'
