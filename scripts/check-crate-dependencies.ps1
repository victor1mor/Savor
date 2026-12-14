# Script de auditoria de dependências entre crates e prevenção de ciclos (Ports & Adapters)
$ErrorActionPreference = "Stop"

Write-Host "==> Verificando dependências entre crates do Savor..." -ForegroundColor Cyan

$cratesDir = Join-Path $PSScriptRoot "..\crates"
$crateManifests = Get-ChildItem -Path $cratesDir -Filter "Cargo.toml" -Recurse

$depMap = @{}

foreach ($manifest in $crateManifests) {
    $content = Get-Content $manifest.FullName -Raw
    $crateName = $manifest.Directory.Name
    $deps = @()

    if ($content -match '(?s)\[dependencies\](.*?)(?:\[|\z)') {
        $depBlock = $matches[1]
        $matchesList = [regex]::Matches($depBlock, '(savor-[a-z0-9-]+)\s*=')
        foreach ($m in $matchesList) {
            $deps += $m.Groups[1].Value
        }
    }

    $depMap[$crateName] = $deps
}

# 1. Regra: savor-domain não depende de adapters nem do core/CLI/daemon
$domainForbidden = @(
    "savor-net", "savor-storage", "savor-media", "savor-js",
    "savor-auth", "savor-download", "savor-config", "savor-extractors",
    "savor-plugin-host", "savor-core", "savor-cli", "savor-daemon", "savor-testkit"
)
foreach ($forbidden in $domainForbidden) {
    if ($depMap["savor-domain"] -contains $forbidden) {
        Write-Error "VIOLAÇÃO: savor-domain não pode depender de $forbidden"
    }
}
Write-Host " [OK] savor-domain não depende de adapters ou camadas superiores." -ForegroundColor Green

# 2. Regra: CLI e daemon não dependem do storage diretamente
if ($depMap["savor-cli"] -contains "savor-storage") {
    Write-Error "VIOLAÇÃO: savor-cli não pode depender diretamente de savor-storage"
}
if ($depMap["savor-daemon"] -contains "savor-storage") {
    Write-Error "VIOLAÇÃO: savor-daemon não pode depender diretamente de savor-storage"
}
Write-Host " [OK] savor-cli e savor-daemon não dependem de savor-storage diretamente." -ForegroundColor Green

# 3. Regra: savor-extractors não depende de savor-core ou savor-storage
if ($depMap["savor-extractors"] -contains "savor-core") {
    Write-Error "VIOLAÇÃO: savor-extractors não pode depender de savor-core"
}
if ($depMap["savor-extractors"] -contains "savor-storage") {
    Write-Error "VIOLAÇÃO: savor-extractors não pode depender de savor-storage"
}
Write-Host " [OK] savor-extractors segue limites do SDK." -ForegroundColor Green

# 4. Detecção de ciclos via ordenação topológica
function Test-Cycle($crate, $visited, $recStack) {
    $visited[$crate] = $true
    $recStack[$crate] = $true

    foreach ($dep in $depMap[$crate]) {
        if (-not $visited[$dep]) {
            if (Test-Cycle $dep $visited $recStack) {
                return $true
            }
        } elseif ($recStack[$dep]) {
            Write-Error "CICLO DETECTADO: $crate -> $dep"
            return $true
        }
    }

    $recStack[$crate] = $false
    return $false
}

$visited = @{}
$recStack = @{}
foreach ($crate in $depMap.Keys) {
    $visited[$crate] = $false
    $recStack[$crate] = $false
}

foreach ($crate in $depMap.Keys) {
    if (-not $visited[$crate]) {
        if (Test-Cycle $crate $visited $recStack) {
            Write-Error "Falha: O grafo de dependências possui ciclo(s)."
        }
    }
}
Write-Host " [OK] Grafo de dependências é um DAG acíclico válido." -ForegroundColor Green

Write-Host "==> Auditoria de dependências concluída com sucesso!" -ForegroundColor Green
