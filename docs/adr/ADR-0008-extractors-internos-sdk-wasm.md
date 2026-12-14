# ADR-0008: Extractors internos → SDK → WASM

Status: Aceita
Data: 2026-07-21

## Contexto

O Savor precisa suportar uma vasta gama de extractors de sites mantendo alta estabilidade e segurança. Uma abordagem estática é ideal para a fase inicial, mas a expansão comunitária exige uma estratégia de plugins dinâmicos e isolados sem comprometer a segurança do sistema hospedeiro.

## Opções

- **Módulos nativos dinâmicos (C FFI / `.so` / `.dll`)**: Sem isolamento de memória; um bug em um plugin pode derrubar ou comprometer todo o processo Savor.
- **Linguagens de script externas (Lua / Python)**: Exigem runtimes pesados e acoplamento a bibliotecas nativas.
- **Evolução em 3 estágios: Extractors nativos em Rust → Extractor SDK padronizado → Plugins isolados WebAssembly (WASM Component Model / WIT)**: Permite amadurecer os contratos do domínio antes de congelar a API de plugins.

## Decisão

Adotar uma **estratégia evolutiva de 3 fases** para os extractors do Savor:
1. **Fase 1 (Inicial)**: Extractors implementados como módulos de código nativo Rust compilados estaticamente no motor.
2. **Fase 2 (Intermediária)**: Formalização de um `savor-extractor-sdk` com abstrações estáveis.
3. **Fase 3 (Expansão)**: Suporte a plugins externos compilados para **WASM (WebAssembly Component Model)** executados em sandbox isolada baseada em permissões explícitas.

## Consequências positivas

- Segurança absoluta para plugins de terceiros (WASM isola acesso ao sistema de arquivos e rede).
- Garantia de que a API do core estará madura antes da exposição da API pública de plugins.
- Portabilidade de extractors entre diferentes arquiteturas e plataformas.

## Consequências negativas

- Overhead de serialização/deserialização na fronteira WASM/Host.
- Complexidade adicional na gestão do runtime WASM (wasmtime).

## Plano de migração

Início com extractors nativos na Fase 5, evolução para SDK e WASM nas Fases subsequentes do roadmap.
