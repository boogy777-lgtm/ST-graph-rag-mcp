$ErrorActionPreference = 'Stop'
& python (Join-Path $PSScriptRoot 'scripts/smoke-rust.py') @args
exit $LASTEXITCODE
