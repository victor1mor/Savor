# Package one prebuilt native target. Never erase an existing distribution.
param(
    [Parameter(Mandatory=$true)][ValidatePattern('^v?[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.-]+)?$')][string]$Version,
    [Parameter(Mandatory=$true)][ValidatePattern('^[A-Za-z0-9_-]+$')][string]$Target,
    [string]$BinaryDir,
    [string]$OutputDir
)
$ErrorActionPreference = "Stop"
$Version = $Version.TrimStart('v')
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
if (-not $BinaryDir) { $BinaryDir = Join-Path $RepoRoot "target\$Target\release" }
if (-not $OutputDir) { $OutputDir = Join-Path $RepoRoot "dist\$Target" }
$BinaryDir = [IO.Path]::GetFullPath($BinaryDir)
$OutputDir = [IO.Path]::GetFullPath($OutputDir)
$Extension = if ($Target -like "*windows*") { ".exe" } else { "" }
$Binaries = @("savor-cli$Extension", "savor-daemon$Extension")
foreach ($Name in $Binaries) {
    $File = Get-Item -LiteralPath (Join-Path $BinaryDir $Name) -ErrorAction Stop
    if ($File.PSIsContainer -or $File.Length -eq 0) { throw "Missing executable: $Name" }
}
if (Test-Path -LiteralPath $OutputDir) { throw "Output already exists; choose a fresh directory: $OutputDir" }
$ArchiveName = "savor-v$Version-$Target"
$StageDir = Join-Path $OutputDir $ArchiveName
New-Item -ItemType Directory -Path $StageDir -Force | Out-Null
foreach ($Name in $Binaries) { Copy-Item -LiteralPath (Join-Path $BinaryDir $Name) -Destination $StageDir }
foreach ($Name in @("LICENSE-MIT", "LICENSE-APACHE", "README.md")) {
    Copy-Item -LiteralPath (Join-Path $RepoRoot $Name) -Destination $StageDir
}
$ZipPath = Join-Path $OutputDir "$ArchiveName.zip"
# Compress-Archive (Windows PowerShell 5.1) grava "\" nos nomes do zip; o padrao do formato e "/".
# O tar do Windows (bsdtar) grava "/".
& (Join-Path $env:SystemRoot "System32\tar.exe") -a -c -f $ZipPath -C $OutputDir $ArchiveName
if ($LASTEXITCODE -ne 0) { throw "tar falhou ao criar $ZipPath" }
$Hasher = [Security.Cryptography.SHA256]::Create()
$Stream = [IO.File]::OpenRead($ZipPath)
try { $Hash = [BitConverter]::ToString($Hasher.ComputeHash($Stream)).Replace('-', '').ToLowerInvariant() }
finally { $Stream.Dispose(); $Hasher.Dispose() }
"$Hash  $ArchiveName.zip" | Set-Content -LiteralPath (Join-Path $OutputDir "SHA256SUMS.txt") -Encoding ascii
Write-Host "Package with both executables: $ZipPath"
