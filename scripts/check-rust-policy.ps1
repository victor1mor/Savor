# Script de validação das políticas de Rust, Toolchain, MSRV e Lints do Savor
$ErrorActionPreference = "Stop"

Write-Host "==> Verificando arquivos de configuração de Toolchain e Lints..." -ForegroundColor Cyan

$requiredFiles = @(
    "rust-toolchain.toml",
    "rustfmt.toml",
    "clippy.toml",
    "docs/POLITICA_RUST.md"
)

foreach ($file in $requiredFiles) {
    if (-not (Test-Path $file)) {
        Write-Error "Arquivo obrigatório ausente: $file"
    }
    Write-Host " [OK] $file presente." -ForegroundColor Green
}

Write-Host "==> Auditando uso não autorizado de 'unsafe' no repositório..." -ForegroundColor Cyan

$unsafeFiles = Get-ChildItem -Recurse -Include *.rs -ErrorAction SilentlyContinue | Where-Object {
    (Select-String -Path $_.FullName -Pattern "unsafe\s*\{" -Quiet) -or
    (Select-String -Path $_.FullName -Pattern "unsafe\s+fn" -Quiet)
}

if ($unsafeFiles) {
    Write-Host " [AVISO] Ocorrências de 'unsafe' encontradas. Verifique se possuem ADR e comentário // SAFETY:" -ForegroundColor Yellow
    foreach ($file in $unsafeFiles) {
        Write-Host "   - $($file.FullName)"
    }
} else {
    Write-Host " [OK] Nenhuma ocorrência de 'unsafe' encontrada no código." -ForegroundColor Green
}

Write-Host "==> Verificação de Políticas Rust concluída com sucesso!" -ForegroundColor Green
