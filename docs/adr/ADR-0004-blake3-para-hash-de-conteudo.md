# ADR-0004: BLAKE3 para hash de conteúdo

Status: Aceita
Data: 2026-07-21

## Contexto

Garantir a integridade dos arquivos baixados, verificar deduplicação e calcular identificadores únicos de conteúdo exige um algoritmo de hashing seguro, extremamente rápido e eficiente para grandes volumes de dados de mídia (arquivos gigabitas).

## Opções

- **MD5 / SHA-1**: Obsoletos e vulneráveis a colisões de hash.
- **SHA-256**: Padrão de indústria seguro, porém significativamente mais lento em CPUs sem instruções específicas de hardware ativadas.
- **BLAKE3**: Algoritmo de hash criptográfico de última geração, baseado em árvore Merkle (tree-hashing), projetado para altíssima vazão em CPUs modernas aproveitando instruções SIMD e multithreading.

## Decisão

Adotar o **BLAKE3** como o algoritmo padrão de hashing de integridade e deduplicação de conteúdo no Savor.

## Consequências positivas

- Velocidade excepcional de hashing (múltiplos GB/s), minimizando gargalos de CPU na verificação de integridade pós-download.
- Segurança criptográfica equivalente a SHA-3 / BLAKE2b.
- Suporte nativo a calculo paralelo via árvore de hashing.

## Consequências negativas

- Caso servidores externos exijam checksums em SHA-256 (ex: headers HTTP `Digest`), o Savor precisará suportar SHA-256 como algoritmo secundário em adaptadores específicos de rede.

## Plano de migração

A integração do BLAKE3 será realizada no módulo `savor-core` durante a Fase 3 (S0023).
