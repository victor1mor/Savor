# JavaScript Runtime

## Decisão

Rust é o núcleo. JavaScript existe somente para lógica que a plataforma entrega em JS, como assinatura, decodificação de parâmetros e desafios compatíveis. TypeScript pode ser usado para desenvolver módulos, mas é compilado antes da distribuição.

## Interface

`evaluate`, `call_function`, `load_module` e `compile/cache`, com limites obrigatórios.

## Sandbox

- sem filesystem.
- sem processos.
- sem rede direta.
- sem variáveis de ambiente.
- memória limitada.
- combustível/tempo limitado.
- módulos permitidos por hash.
- inputs/outputs serializáveis e limitados.

## Backend inicial

Um adapter QuickJS embutido é candidato preferencial por portabilidade e footprint; a escolha final é validada por spike e ADR. Extractors não conhecem a implementação.

## Web APIs

O runtime de JavaScript oferece apenas polyfills mínimos e versionados, sem DOM completo.

O núcleo pode iniciar um navegador real em um processo separado para o [OneDrive pessoal](../extractors/onedrive-publico.md). Essa exceção usa uma sessão descartável sem conta. Ela não dá ao QuickJS nem aos plugins acesso ao navegador, à rede ou ao sistema de arquivos.

## Cache

Bytecode/script cache por extractor, versão, URL de origem e hash. Invalidar em mudança de runtime ou política.
