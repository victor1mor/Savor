# ADR-0010: CLI/core antes de daemon/API

Status: Aceita
Data: 2026-07-21

## Contexto

A construção do Savor envolve múltiplas superfícies de interface: biblioteca Rust (`savor-core`), binário CLI (`savor`), daemon de segundo plano (`savord`) e API HTTP REST. Tentar implementar todas as camadas simultaneamente fragmenta o foco e dificulta a estabilização das regras de negócio do motor.

## Opções

- **Desenvolver a API HTTP / Daemon primeiro**: Exige definir contratos de rede e protocolos IPC antes que os tipos e comportamentos do domínio estejam consolidados.
- **Desenvolver GUI / Frontend primeiro**: Foco prematuro em interface visual sem um motor funcional subjacente.
- **Desenvolver o núcleo (`savor-core`) e a interface CLI (`savor`) prioritariamente**: Foca no motor puro, possibilitando testes automatizados robustos e uso via linha de comando antes de adicionar camadas de serviço.

## Decisão

Priorizar estritamente o desenvolvimento do **núcleo em Rust (`savor-core`)** e da **ferramenta de linha de comando (`savor` CLI)**. O daemon (`savord`) e a API HTTP REST serão construídos como consumidores do `savor-core` em fases posteriores da especificação.

## Consequências positivas

- Ciclo de feedback rápido e automação simples de testes de integração via linha de comando.
- Garantia de que a biblioteca Rust central possui uma API limpa e estável antes de ser exposta via HTTP.
- Facilidade de depuração em ambiente de terminal local.

## Consequências negativas

- Recursos de controle remoto, múltiplos usuários e interfaces web serão disponibilizados apenas em fases avançadas do desenvolvimento.

## Plano de migração

A especificação de arquitetura dá prioridade à CLI e ao núcleo do Savor.
