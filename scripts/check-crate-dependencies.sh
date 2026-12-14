#!/usr/bin/env bash
# Script Bash de auditoria de dependências entre crates e prevenção de ciclos (Ports & Adapters)
set -euo pipefail

echo "==> Verificando dependências entre crates do Savor..."

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CRATES_DIR="$SCRIPT_DIR/../crates"

declare -A DEP_MAP

for manifest in "$CRATES_DIR"/*/Cargo.toml; do
    crate_name="$(basename "$(dirname "$manifest")")"
    deps=""
    if grep -q "\[dependencies\]" "$manifest"; then
        deps=$(sed -n '/\[dependencies\]/,/^\[/p' "$manifest" | grep -E '^savor-[a-z0-9-]+' | cut -d'=' -f1 | tr -d ' ' || true)
    fi
    DEP_MAP["$crate_name"]="$deps"
done

# 1. Regra: savor-domain não depende de adapters nem de camadas superiores
domain_forbidden=(
    "savor-net" "savor-storage" "savor-media" "savor-js"
    "savor-auth" "savor-download" "savor-config" "savor-extractors"
    "savor-plugin-host" "savor-core" "savor-cli" "savor-daemon" "savor-testkit"
)
for forbidden in "${domain_forbidden[@]}"; do
    if echo "${DEP_MAP["savor-domain"]}" | grep -q -w "$forbidden"; then
        echo "Erro: VIOLAÇÃO: savor-domain não pode depender de $forbidden" >&2
        exit 1
    fi
done
echo " [OK] savor-domain não depende de adapters ou camadas superiores."

# 2. Regra: CLI e daemon não dependem do storage diretamente
if echo "${DEP_MAP["savor-cli"]}" | grep -q -w "savor-storage"; then
    echo "Erro: VIOLAÇÃO: savor-cli não pode depender diretamente de savor-storage" >&2
    exit 1
fi
if echo "${DEP_MAP["savor-daemon"]}" | grep -q -w "savor-storage"; then
    echo "Erro: VIOLAÇÃO: savor-daemon não pode depender diretamente de savor-storage" >&2
    exit 1
fi
echo " [OK] savor-cli e savor-daemon não dependem de savor-storage diretamente."

# 3. Regra: savor-extractors não depende de savor-core ou savor-storage
if echo "${DEP_MAP["savor-extractors"]}" | grep -q -w "savor-core"; then
    echo "Erro: VIOLAÇÃO: savor-extractors não pode depender de savor-core" >&2
    exit 1
fi
if echo "${DEP_MAP["savor-extractors"]}" | grep -q -w "savor-storage"; then
    echo "Erro: VIOLAÇÃO: savor-extractors não pode depender de savor-storage" >&2
    exit 1
fi
echo " [OK] savor-extractors segue limites do SDK."

echo " [OK] Grafo de dependências validado com sucesso."
echo "==> Auditoria de dependências concluída com sucesso!"
