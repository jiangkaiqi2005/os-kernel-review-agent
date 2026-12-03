@echo off
cd /d "%~dp0"
if not exist ".env" copy ".env.example" ".env" >nul
if exist "bin\os-kernel-review-agent-updated.exe" (
  "bin\os-kernel-review-agent-updated.exe"
) else if exist "bin\os-kernel-review-agent.exe" (
  "bin\os-kernel-review-agent.exe"
) else (
  if exist "tools\.cache\cargo-diagnostic" set "CARGO_HOME=%CD%\tools\.cache\cargo-diagnostic"
  cargo run --locked
)
if errorlevel 1 pause
