# Bluesky no Savor 0.5.0

## Arquivos originais

Em 16/12/2026, a CLI no Windows baixou quatro arquivos de três publicações
públicas com `Savor/1.0`, sem conta, chave ou navegador.

```powershell
savor-cli download "<link da publicação>" --format best --concurrency 2 -o midia --json
```

O teste buscou cada original separadamente com `com.atproto.sync.getBlob`.
O SHA-256 de cada saída da CLI coincidiu com o da leitura independente e
com o digest do identificador de conteúdo (CID) registrado pelo Bluesky.

| Arquivo | Dimensões | Bytes | SHA-256 da CLI e da leitura direta |
| --- | --- | ---: | --- |
| Foto | 3200 × 4000 | 1.843.720 | `6d0c046719b4dc71519249ad5f7060a799367ca7ccb182870479367fc8e4147b` |
| Galeria, foto 1 | 1020 × 1020 | 85.884 | `92f190b6ae24cce6d6418919b07838d5e4828ed2213ea4a9b4ac630851d9976c` |
| Galeria, foto 2 | 1020 × 1020 | 89.703 | `df985fe8474899b103902a3874d99cadf33acb3e676b1e7e6ca5f4fcfd002edd` |
| Vídeo | 1920 × 1080 | 69.432.886 | `fe98d7071556402cc1750051b1e6beb525b708679e5c7cd470f36c4bcc6cda85` |

O player oferecia HLS em 640 × 360 e 1280 × 720. O original era um MP4
com vídeo H.264 de 1920 × 1080 e áudio AAC estéreo a 48 kHz.
O ffprobe identificou as três fotos como JPEG.
O FFmpeg decodificou os quatro arquivos sem erro.
As três execuções terminaram com código 0 e sem diretório de preparação.

## Galeria nativa de oito fotos

Uma quarta publicação usava `app.bsky.embed.gallery`.
A CLI 0.5.0 baixou as oito imagens na ordem do registro, sem deixar arquivos
na área de preparação. Os JPEGs mediam 2250 × 2813 pixels e somaram 13.758.928 bytes.
O SHA-256 de cada arquivo coincidiu com o digest do CID daquela posição.
O ffprobe e a decodificação completa com o FFmpeg passaram para todas as fotos.

| Posição | Bytes | SHA-256 |
| ---: | ---: | --- |
| 1 | 1.274.124 | `adb417ab8ec083697838fc96d3ded18f61e0bb725c6fab2eb95e3b02387c641c` |
| 2 | 1.740.430 | `e86c69a0b67a5e198ba6ce5232ee1cbaa028604f56fd7ce887bbc815f0f53414` |
| 3 | 1.781.744 | `c718059809c3414b0202a5716500294ec4e067859d6374dfb5aa618e3b5f186b` |
| 4 | 1.721.728 | `75f3b224c0e67227e3146f1455bf15a0ef4ea09d14c3c0b300dcfcf62efee761` |
| 5 | 1.946.164 | `ea5f8aef383c8431fdb2ad090aebbcc02957f3ac9024f9390ed89e345adb200d` |
| 6 | 1.686.309 | `7fac75469090ff47e20cac345ed24ddc429f2c1f55786c57ba62e67f95f32751` |
| 7 | 1.794.852 | `1f3e02a721c73dd805b7181d955b11ded494b2779f73f27ffee57d180e16f3da` |
| 8 | 1.813.577 | `6a1034ea88bdbfc76ca2f788fc68b2c933ded9b458415149b77ed3cf2e0ce264` |

## Lives e playlists

O [selo LIVE](https://bsky.social/about/blog/01-26-2026-whats-next-at-bluesky)
leva a uma transmissão em outro serviço. Os registros públicos examinados
apontavam para o Streamplace. O extrator não abre esses links.

Uma lista pública consultada retornou dez perfis.
O feed de vídeos reúne publicações individuais.
A consulta ao feed oficial de vídeos exigiu autenticação e foi interrompida.
Não foi identificada uma playlist nativa de vários vídeos nos esquemas examinados.
No vídeo da prova, o manifesto HLS descrevia duas versões do mesmo arquivo.
Veja as [referências dos esquemas](../extractors/bluesky.md).

## Como repetir o canário

Use publicações públicas que você tenha autorização para baixar.
Forneça os links e os SHA-256 dos originais em variáveis locais.
A ordem dos hashes da sequência deve seguir a das fotos na publicação.

| Amostra | Link da publicação | SHA-256 esperado |
| --- | --- | --- |
| Foto | `SAVOR_BLUESKY_PHOTO_URL` | `SAVOR_BLUESKY_PHOTO_SHA256` |
| Duas ou mais fotos | `SAVOR_BLUESKY_GALLERY_URL` | `SAVOR_BLUESKY_GALLERY_SHA256`, valores separados por vírgula |
| Vídeo com áudio | `SAVOR_BLUESKY_VIDEO_URL` | `SAVOR_BLUESKY_VIDEO_SHA256` |

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p savor-testkit --test bluesky_extractor_test
cargo test --workspace --locked -- --ignored bluesky
```

Os três testes ao vivo exigem ffprobe e as variáveis indicadas.
Os endereços das publicações não ficam no repositório.

## Erros e limites

A CLI recusou uma rota de feed com código 2 e uma publicação inexistente
com código 6. Os testes sem rede cobrem 404, remoção, login, bloqueio,
DRM, 429 com `Retry-After` e erros do servidor.
Não foram baixados conteúdos privados ou protegidos.
A prova não cobre todos os servidores federados, formatos de imagem ou regiões.
