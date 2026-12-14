# ADR-0011: Sem integração com ferramentas de referência

Status: Aceita
Data: 2026-07-21

## Contexto

Ferramentas legadas de download de mídia escritas em Python, como `yt-dlp` ou `gallery-dl`, possuem ampla cobertura de sites, mas carregam débito técnico de arquitetura, dependência do intérprete Python, modelo de execução síncrono/monolítico e uso de licenças e padrões heterogêneos.

## Opções

- **Criar wrappers em Rust que invocam binários executáveis de `yt-dlp` ou `gallery-dl`**: Solução rápida para suporte a sites, mas acopla o Savor a dependências externas em Python, impede controle de concorrência refinado e viola os objetivos de performance nativa do projeto.
- **Utilizar bindings FFI/Python (PyO3)**: Requer incluir o intérprete CPython no runtime do Savor, elevando drasticamente o consumo de memória e complexidade de distribuição.
- **Desenvolver o Savor como um motor 100% nativo e independente**: Implementar extractors, algoritmos de rede, parse de manifests e lógica de download nativamente em Rust sem qualquer dependência ou fallback para ferramentas legadas.

## Decisão

Adotar uma política estrita de **não integração, inclusão ou encapsulamento (wrappers) de ferramentas de referência externas como `yt-dlp` ou `gallery-dl`**. O Savor é projetado e construído como um motor de mídia nativo e autônomo em Rust.

## Consequências positivas

- Controle total sobre o consumo de memória, concorrência async, tratamento de erros e integridade de tipos.
- Binário compilado nativo zero-dependency sem necessidade de Python no ambiente do usuário.
- Arquitetura limpa alinhada aos princípios do projeto.

## Consequências negativas

- Extractors para os 100 sites do roadmap precisam ser desenvolvidos nativamente do zero no ecossistema Rust.

## Plano de migração

O Savor implementa os extratores e o download sem executar baixadores externos.
