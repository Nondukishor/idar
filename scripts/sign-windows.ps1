# Called by the Tauri bundler for every binary it signs (signCommand, "%1").
# Fails closed: a release build stops when signing is not configured or fails.
# Required environment:
#   FS_SIGN_THUMBPRINT  SHA-1 thumbprint of a code-signing certificate in the
#                       current user's or machine's certificate store (or HSM CSP)
#   FS_TIMESTAMP_URL    RFC 3161 timestamp server from the certificate provider
param([Parameter(Mandatory = $true)][string]$Path)
$ErrorActionPreference = 'Stop'

foreach ($name in 'FS_SIGN_THUMBPRINT', 'FS_TIMESTAMP_URL') {
    if (-not [Environment]::GetEnvironmentVariable($name)) {
        Write-Error "$name is not set. Refusing to produce an unsigned release artifact."
        exit 1
    }
}
if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
    Write-Error "Nothing to sign at $Path"
    exit 1
}
$signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
if (-not $signtool) {
    Write-Error 'signtool.exe was not found on PATH. Install the Windows SDK signing tools.'
    exit 1
}

& $signtool.Source sign /fd sha256 /sha1 $env:FS_SIGN_THUMBPRINT /tr $env:FS_TIMESTAMP_URL /td sha256 $Path
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
& $signtool.Source verify /pa /all $Path
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
