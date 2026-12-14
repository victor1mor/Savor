#!/usr/bin/env bash
set -euo pipefail

echo "==> Verificando arquivos de configuração de Toolchain e Lints..."

required_files=(
    "rust-toolchain.toml"
    "rustfmt.toml"
    "clippy.toml"
    "docs/POLITICA_RUST.md"
)

for file in "${required_files[@]}"; do
    if [ ! -f "$file" ]; then
        echo "Erro: Arquivo obrigatório ausente: $file" >&2
        exit 1
    fi
    echo " [OK] $file presente."
done

echo "==> Auditando uso não autorizado de 'unsafe' no repositório..."

unsafe_count=$(find . -name "*.rs" -type f -exec grep -EHn "unsafe[[:space:]]*(\{|fn)" {} + 2>/dev/null | wc -l || true)

if [ "$unsafe_count" -gt 0 ]; then
    echo " [AVISO] Ocorrências de 'unsafe' encontradas ($unsafe_count). Verifique ADR e comentários // SAFETY:"
    find . -name "*.rs" -type f -exec grep -EHn "unsafe[[:space:]]*(\{|fn)" {} + 2>/dev/null || true
else
    echo " [OK] Nenhuma ocorrência de 'unsafe' encontrada no código."
fi

echo "==> Verificação de Políticas Rust concluída com sucesso!"
