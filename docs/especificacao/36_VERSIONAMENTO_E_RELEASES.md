# Versionamento e Releases

## SemVer

- major: quebra de API/config/DB/plugin contract.
- minor: recurso compatível.
- patch: correção compatível.

## Versionamentos independentes

- Savor application.
- extractor SDK.
- HTTP API.
- config schema.
- DB schema.
- WIT plugin world.

## Canais

- nightly: automático, sem estabilidade.
- beta: testes ampliados, migrações revisadas.
- stable: critérios completos.

## Release checklist

changelog, migrations, SBOM, audit, builds, smoke tests, checksums, assinatura, docs, health dos 10 sites iniciais e rollback documentado.

## Depreciação

Aviso por ao menos uma minor release ou período documentado. Banco/config recebem migrador; nunca exigir edição manual sem ferramenta.
