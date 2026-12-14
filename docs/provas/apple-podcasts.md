# Apple Podcasts (S0393)

## Verificação de 14/12/2026

O episódio anterior passou a oferecer áudio gratuito. O catálogo do programa 20/20 da ABC ofereceu o episódio `1000789049943` somente para assinantes. O comando `inspect` recusou o acesso com código 4. A amostra local antiga continua exercitando o formato original sem rede.

## Registro anterior


Medições em 02/12/2026, com User-Agent Savor/1.0, sem conta e sem cookies reais.

A [página pública de Lawyer Up](https://podcasts.apple.com/us/podcast/lawyer-up/id394775318?i=1000803664923) respondeu HTTP 200 (155.099 bytes). Seu JSON `serialized-server-data` lista as versões `STDQ` (áudio público) e `PSUB` (assinatura). O Savor usa a página porque a URL `STDQ` coincide com o `enclosure` do mesmo episódio no feed do editor. A consulta pública de lookup foi dispensada. [Feed de 99% Invisible](https://feeds.simplecast.com/BqbsxVfO)

A [página exclusiva para assinantes](https://podcasts.apple.com/us/podcast/100-objects-27-desert-storm-trading-cards/id394775318?i=1000803834537) respondeu HTTP 200 e trouxe somente `PSUB`. Ao pedir o episódio inexistente `i=1000000000000`, a Apple redirecionou ao programa com HTTP 200. O extrator confere o identificador do episódio antes de aceitar o áudio.

As três fixtures HTML foram reduzidas ao estado usado pelo extrator. As URLs de assinatura e os campos de sessão da página foram omitidos. A URL pública do enclosure foi preservada.

## Download pela CLI (02/12/2026, conferido pelo Claude)

Comando, sem conta e sem cookies:

```
savor-cli download "https://podcasts.apple.com/us/podcast/lawyer-up/id394775318?i=1000803664923" -o <pasta>
```

| Medida | Resultado |
|---|---|
| Código de saída | 0, estado `completed` |
| Arquivo | `.mp3`, 48.819.738 bytes |
| SHA-256 do arquivo da CLI | `4c26a3f539d818581e2d347aa479c220d0e2db696fb67f20740908adf5ad8506` |
| SHA-256 do enclosure baixado 2 vezes com curl | o mesmo, nas 2 vezes |
| blake3 informado pela CLI | `efa3b76be2c55f1e66847194aa99abf832a0ef72ca3d8d092727e4c61351ddc6` |
| ffprobe | MP3, 44.100 Hz, 2 canais, 3.030 s (50 min 30 s), 128 kbit/s; capa PNG embutida |

O arquivo da CLI é byte a byte o arquivo que o editor publica.

O editor insere propaganda no áudio. Se ela mudar, o tamanho e o SHA-256 mudam. Por isso o teste ao vivo exige mais de 10 MB e confere que o blake3 informado é o do arquivo gravado, em vez de fixar o número.

## Recusas pela CLI (02/12/2026)

| Endereço | Código | Mensagem |
|---|---|---|
| Episódio só para assinantes (`i=1000803834537`) | 4 | `EXTRACT_AUTH_REQUIRED`: exclusivo para assinantes |
| Episódio inexistente (`i=1000000000000`) | 6 | `EXTRACT_FAILED`: episódio não encontrado |
| Programa inteiro, sem `?i=` | 2 | `EXTRACT_UNSUPPORTED_URL`: programa inteiro ainda não suportado |
| Álbum do `music.apple.com` | 5 | `EXTRACT_DRM_PROTECTED`: não contorna DRM |

## Testes

- `cargo test --workspace --locked`: 1071 passaram, 0 falharam.
- `cargo test --workspace --locked -- --ignored apple_podcasts`: 3 passaram (download real, cookies inventados sem vazamento na saída nem no SQLite, e as 4 recusas).

## Não provado

- Login real de assinante: sem conta. Com cookies inventados, o episódio público baixa igual e nenhum valor de cookie aparece na saída nem no banco.
- HTTP 429 e 5xx da Apple: só em teste sem rede.
