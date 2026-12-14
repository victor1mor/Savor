# ADR-0007: JS sandbox sem headless na primeira versão

Status: Aceita
Data: 2026-07-21

## Contexto

Alguns extractors de sites necessitam avaliar pequenos scripts JavaScript ofuscados (ex: cálculos de assinatura de player, desafiadores de URL ou decodificação de tokens). Lançar navegadores headless completos adiciona centenas de megabytes de dependências e reduz drasticamente o desempenho.

## Opções

- **Navegador Headless completo (Playwright / Puppeteer / Chromium)**: Resolve interações complexas de DOM, mas consome centenas de MB de memória, possui inicialização lenta e exige instalação de binários externos pesados.
- **Avaliação remota / API externa**: Dependência de terceiros e violação de privacidade.
- **Engine JavaScript embutida (QuickJS / Boa) em sandbox isolada**: Executa JavaScript puro em memória com consumo mínimo de recursos (~poucos MBs) e startup sub-milissegundo.

## Decisão

Utilizar um **runtime JavaScript embutido e isolado (sandbox)** na primeira versão do Savor (ex: adaptador QuickJS em Rust), sem dependência de navegadores headless completos. O código JavaScript é pré-compilado a partir do código-fonte TypeScript antes da distribuição.

## Consequências positivas

- Footprint extremamente leve de memória e CPU.
- Execução determinística e rápida de scripts de assinatura.
- Nenhuma dependência de instalação do Chromium ou ferramentas de automação de browser.

## Consequências negativas

- Sites que exigem simulação completa de DOM de navegador ou apis de WebGL/Canvas não serão suportados via JS puro e exigirão mocks sintéticos no extractor.

## Plano de migração

A crate `savor-js` com adaptador QuickJS será avaliada por spike na Fase 8 (S0095) e integrada ao `ExtractContext`.
