# ADR-0003: SQLite como persistência inicial

Status: Aceita
Data: 2026-07-21

## Contexto

O motor de downloads precisa persistir o estado dos jobs, fila de execução, histórico de downloads, metadados extraídos e dados de integridade localmente de forma resiliente, transacional (ACID) e sem exigir instalação de servidores de banco de dados externos.

## Opções

- **Arquivos JSON/YAML planos**: Simples de inspecionar, mas propensos a corrupção em falhas repentinas de energia/processo e ineficientes para consultas estruturadas/concorrentes.
- **Key-Value Store embarcado (ex: RocksDB / sled)**: Excelente desempenho de leitura/escrita chave-valor, mas carece de capacidades relacionais avançadas para relatórios e pesquisas complexas na fila.
- **SQLite**: Banco de dados relacional embarcado em arquivo único, maduro, transacional (ACID), com suporte a WAL (Write-Ahead Logging) e consultas SQL avançadas.

## Decisão

Adotar o **SQLite** como o mecanismo inicial e padrão de persistência de dados no Savor através da crate `savor-persistence`. A evolução do esquema será gerenciada por migrações irreversíveis e versionadas.

## Consequências positivas

- Garantia transacional contra corrupção de dados durante quedas de sistema ou interrupções da aplicação.
- Portabilidade total: o banco de dados é um arquivo local (.db/.sqlite).
- Capacidade de consulta estruturada sobre o estado da fila e histórico de downloads.

## Consequências negativas

- Concorrência de escrita limitada em comparação a servidores Client-Server (mitigada por modo WAL e controle de escrita no worker de fila).

## Plano de migração

Implementação do esquema relacional e migrações planejada na Fase 2 e 4 (S0026/S0027).
