# ADR-0002: Arquitetura ports-and-adapters por crates

Status: Aceita
Data: 2026-07-21

## Contexto

O Savor necessita de uma arquitetura limpa, extensível e modular para isolar as regras de negócio centrais (download, resolução de formatos, cálculo de integridade, gestão de fila) de detalhes de infraestrutura (banco de dados SQLite, cliente HTTP reqwest, utilitários de mídia FFmpeg, runtimes JS).

## Opções

- **Monólito único (single crate)**: Simplicidade inicial, mas facilita acoplamento indevido e dificulta a substituição de componentes ou criação de SDKs de terceiros.
- **Camadas tradicionais (Layered Architecture em módulo único)**: Permite separação lógica, mas não impede acoplamento em tempo de compilação entre módulos internos.
- **Ports and Adapters (Hexagonal Architecture) dividida em crates Cargo independentes**: Define contratos (traits) no núcleo (`savor-core`) e implementações concretas em crates adaptadoras isoladas (`savor-persistence`, `savor-media`, `savor-http`).

## Decisão

Adotar a **Arquitetura Ports and Adapters (Hexagonal)** fisicamente separada através de um Cargo Workspace com crates dedicadas. O domínio e os contratos públicos residem no núcleo, enquanto adapters externos implementam os traits definidos. Dependências diretas entre adapters são proibidas.

## Consequências positivas

- Testabilidade total do núcleo via adapters simulados (mocks/testkit).
- Flexibilidade para substituir adapters (ex: alterar engine JS ou backend de mídia) sem impactar as regras de negócio.
- Limites claros de compilação impedem acoplamentos indesejados entre subsistemas.

## Consequências negativas

- Necessidade de manter interfaces e DTOs de conversão na fronteira das crates.
- Gerenciamento de múltiplas crates dentro do workspace Rust.

## Plano de migração

A estrutura de crates será materializada na Fase 1 (S0006/S0007).
