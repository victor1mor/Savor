# Motor de Download

## Objetivos

Transferência correta, retomável, limitada e observável. Velocidade é otimizada apenas depois da correção.

## Staging

Cada artefato usa diretório de staging por job. Nomes temporários são internos e não derivados diretamente do título. O arquivo final só aparece após commit atômico.

## HTTP direto

- `Range` quando servidor aceita.
- validação de `ETag`, `Last-Modified`, tamanho e URL efetiva.
- retomada apenas se identidade remota for compatível.
- recomeçar com evento explícito quando não for seguro retomar.
- suporte a content-disposition sem confiar cegamente no filename remoto.

## Concorrência

- limite global.
- limite por host.
- limite por job.
- limite de fragmentos.
- fairness para evitar que uma galeria monopolize workers.

## Checkpoint

Persistir bytes confirmados, fragmentos concluídos, identidade remota, tentativa e timestamp. Checkpoint deve ser idempotente.

## Escrita

- preallocation opcional.
- flush configurável.
- `fsync` antes do commit quando modo durável estiver ativo.
- sparse files apenas com suporte explícito da plataforma.

## Falhas

Classificar em transitória, permanente, autenticação, limitação, conteúdo removido, mudança remota, integridade ou política.
