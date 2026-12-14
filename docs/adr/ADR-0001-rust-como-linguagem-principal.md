# ADR-0001: Rust como linguagem principal

Status: Aceita
Data: 2026-07-21

## Contexto

O desenvolvimento do motor Savor exige alta performance de I/O e processamento, segurança de memória sem garbage collection, concorrência segura (async/await), baixo consumo de recursos e portabilidade entre múltiplos sistemas operacionais (Windows, Linux, macOS).

## Opções

- **C / C++**: Alta performance, mas elevado risco de vazamento de memória, buffer overflows e falta de gerenciamento de dependências padronizado.
- **Go**: Boa concorrência e compilação rápida, mas presença de Garbage Collector (GC), ausência de controle refinado de memória e ecossistema menos focado em abstrações de custo zero.
- **Python / Node.js**: Desenvolvimento rápido, mas dependência de runtimes pesados e baixa performance em operações intensivas.
- **Rust**: Segurança de memória garantida em tempo de compilação sem GC, sistema de tipos expressivo, performance equivalente a C/C++, forte ecossistema assíncrono (`tokio`) e gerenciador de pacotes integrado (`cargo`).

## Decisão

Adotar **Rust** (edição 2021/2024) como a linguagem principal para a implementação de todos os componentes centrais, crates e ferramentas CLI do projeto Savor.

## Consequências positivas

- Garantia de segurança de memória e ausência de data races em tempo de compilação.
- Alta performance e previsibilidade na execução sem pausas de Garbage Collector.
- Binário único compilado nativamente para cada plataforma alvo.
- Reuso eficiente de código através do sistema de crates e Cargo workspace.

## Consequências negativas

- Curva de aprendizado mais íngreme para novos contribuidores.
- Tempos de compilação maiores em comparação com linguagens interpretadas ou Go.

## Plano de migração

Não aplicável (decisão tomada na concepção inicial do projeto).
