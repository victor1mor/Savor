# Política de Compatibilidade de Extractors

## Estados

- `planned`: somente documentação.
- `experimental`: funcionalidade parcial, sem garantia.
- `stable`: contratos e testes completos.
- `degraded`: suporte limitado por uma falha parcial ou pela falta de confirmação de um caso antes coberto.
- `auth-required`: funciona somente com cookies.
- `region-restricted`: dependente de região.
- `broken`: incompatível atualmente.
- `retired`: removido por decisão documentada.

## Health

Canaries periódicos usam URLs públicas de teste sem conteúdo privado. Falhas não causam update automático destrutivo; abrem relatório e alteram estado após confirmação.

## SLA do projeto

Não há garantia de disponibilidade de terceiros. O Savor garante transparência do estado, testes reproduzíveis e não mascarar falhas.

## Mudanças

Hotfix de extractor não pode modificar schema público do core. Mudança incompatível exige atualização do SDK/ADR.
