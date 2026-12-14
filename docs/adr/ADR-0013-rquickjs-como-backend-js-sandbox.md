# ADR-0013: rquickjs como backend JS Sandbox
Status: Aceita
Data: 2026-08-07
Contexto: A arquitetura do Savor precisa executar lógicas extraídas em JavaScript (ex: desafios, parse de metadata) provenientes de extractors em um ambiente totalmente isolado (Fase 16, S0095-S0100). É essencial aplicar limites de tempo e memória.
Opções:
1. QuickJS (via rquickjs): Leve, suporte assíncrono nativo em Rust, permite definir limites de instrução (fuel) e memória, não acopla APIs Node/Web por padrão.
2. v8 (via v8-rs ou deno_core): Mais rápido, mas muito pesado e compilação complexa; excessivo para scripts simples.
3. Boa (engine em Rust puro): Promissor, mas sem suporte completo a todos os recursos modernos do ES6 e limites estritos comprovados em produção.
Decisão: Utilizar o engine QuickJS por meio do crate `rquickjs` como backend principal da trait `JavaScriptRuntime`.
Consequências positivas:
- Footprint e tempo de compilação reduzidos comparados ao v8.
- Segurança reforçada através de limites estritos e isolamento sem filesystem ou rede.
Consequências negativas:
- Performance de execução será menor que v8 para scripts de longa duração, o que é mitigável já que os scripts esperados são muito curtos.
Plano de migração: N/A, implementação inicial da trait `JavaScriptRuntime` no crate `savor-js`.
