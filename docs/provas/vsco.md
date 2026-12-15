# VSCO — prova de download em 15/12/2026

O Savor 0.2.0 baixou uma foto e um vídeo de publicações públicas individuais.
As duas execuções da CLI usaram a seleção padrão, sem conta, com `Savor/1.0`.
Os arquivos salvos foram idênticos aos obtidos diretamente dos servidores de mídia.

| Arquivo | Dimensões | Bytes | SHA-256 da CLI e do CDN |
| --- | --- | ---: | --- |
| JPEG | 1537 × 1537 | 228.670 | `cd5ff0460b0bfdecbc3fb263efd0991c5cda771b5767037a0a8eb3e6965b93df` |
| MP4 H.264 | 360 × 640 | 88.740 | `1139011e6a4afa8b16fa06c650feb9518d475922090cb85d3529eb5bc664b5c7` |

## Como a qualidade foi conferida

A página da foto anunciava uma prévia de 1200 × 1200 para compartilhamento.
O Savor baixou a imagem de 1537 × 1537 em `responsiveUrl`, sem pedir redução.
A página do vídeo oferecia a capa e um MP4 em `videoUrl`.
O MP4 durou 2,5 segundos e já veio sem faixa de áudio na origem.

Para obter a referência, uma leitura independente do objeto `medias` no HTML
identificou os endereços dos arquivos. Uma requisição direta a cada CDN usou
o transporte HTTP nativo do Savor, sem passar pelo extrator nem pelo plano
de download. Ambas retornaram HTTP 200. A comparação usou o SHA-256 de todos
os bytes. O `ffprobe` confirmou as dimensões e o `ffmpeg` decodificou os dois
arquivos sem erros. A CLI retornou 0 em ambos e removeu a área temporária.

## Como repetir

Escolha um link público de foto JPEG e outro de vídeo MP4.
Os endereços identificam os perfis e ficam fora do repositório.
No PowerShell, defina `SAVOR_VSCO_PHOTO_URL` e `SAVOR_VSCO_VIDEO_URL`
no ambiente da sessão. Use uma pasta nova para cada execução.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
cargo test --workspace --locked -- --ignored vsco
savor-cli download "$env:SAVOR_VSCO_PHOTO_URL" -o foto
savor-cli download "$env:SAVOR_VSCO_VIDEO_URL" -o video
Get-ChildItem foto, video -File | Get-FileHash -Algorithm SHA256
```

O canário precisa do `ffprobe`. Ele verifica o tipo, a assinatura do arquivo
e as dimensões anunciadas para cada publicação. A comparação com o CDN é
separada. Para outras publicações, compare com os respectivos arquivos
de referência, pois os valores da tabela só valem para as duas amostras.

## Limites

- Perfis inteiros, galerias, coleções e journals ficam fora do escopo.
  A CLI recusou três rotas incompatíveis com código 2.
- O site pode responder com HTTP 403 mesmo em publicações públicas.
  Isso ocorreu em sondagens. O Savor respeita a recusa.
- Os testes sem rede simulam conteúdo privado ou login (4), DRM (5),
  remoção, HTTP 404 e 410 (6), 429 com `Retry-After` e falhas 5xx.
- Vídeo com som e fotos em outros formatos não foram validados ao vivo.
  A prova cobre a maior versão oferecida pelas páginas testadas.
  Ela não mede o arquivo anterior ao processamento feito pelo VSCO.

Veja a [especificação do extrator](../extractors/vsco.md).
