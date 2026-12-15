# OneDrive pessoal — prova de 15/12/2026

A CLI baixou uma imagem PNG e um vídeo MP4 a partir de links individuais públicos.
Os dois arquivos são idênticos, byte por byte, aos originais obtidos em sessões
independentes pelo botão de download do OneDrive.

| Arquivo | Dimensões | Bytes | SHA-256 do original e da CLI |
| --- | --- | ---: | --- |
| PNG | 1509 × 506 | 39.685 | `9430d7b35ce6d6567b3c07734b56bdad820a015a8b5ebae82ad7791c43dadbe8` |
| MP4, H.264 e AAC | 936 × 780 | 132.636.591 | `ca6293a35075ceab9368816b5c5257864a84f49e2af0d7eb43e45e4ce6853307` |

## Como foi conferido

O Edge abriu cada compartilhamento em um contexto temporário sem conta.
O botão oficial forneceu o arquivo de referência diretamente do OneDrive.
Em seguida a CLI usou o mesmo compartilhamento e a opção `--format best`.
O SHA-256 foi calculado sobre os arquivos completos. O ffprobe conferiu
dimensões e codecs. Na validação da CLI 0.3.0, o vídeo saiu com código 0.
A primeira tentativa da foto saiu com código 6 durante a transferência,
sem novo HTTP 403. A causa dessa falha pontual não foi identificada.
A repetição isolada saiu com código 0. Ambos os downloads concluídos
removeram a pasta de preparação. Os arquivos de teste e links ficam fora do projeto.

No mesmo Edge e com a mesma imagem, o visualizador respondeu HTTP 200
com a identificação normal do navegador e HTTP 403 com `Savor/1.0`.
A inversão da ordem, com JavaScript desligado, reproduziu os resultados.
A última etapa do redirecionamento também descartou a opção `download=1`.

A identificação do cliente HTTP continua sendo `Savor/1.0`.
Para esse bloqueio do visualizador do OneDrive, o Savor abre um navegador
real separado, sem importar o perfil pessoal. A inspeção lê o tipo e tamanho
do original. A transferência usa o botão oficial e verifica a assinatura e o
tamanho antes de publicar o arquivo no destino.

## Como repetir

Siga as [instruções do extrator](../extractors/onedrive-publico.md).
Use links públicos de mídia individual com permissão de download.
Obtenha primeiro cada arquivo pelo botão oficial em uma sessão separada.

Defina `SAVOR_ONEDRIVE_PHOTO_URL` e `SAVOR_ONEDRIVE_VIDEO_URL` no ambiente
de teste. Para as referências, defina `SAVOR_ONEDRIVE_SHA256` para a foto
e `SAVOR_ONEDRIVE_VIDEO_SHA256` para o vídeo. Calcule cada hash sobre o
arquivo obtido de forma independente.

```powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
savor-cli download "$env:SAVOR_ONEDRIVE_PHOTO_URL" -o foto --format best
savor-cli download "$env:SAVOR_ONEDRIVE_VIDEO_URL" -o video --format best
Get-ChildItem foto,video -File | Get-FileHash -Algorithm SHA256
cargo test --workspace --locked -- --ignored onedrive
```

## Limites

Prova no Windows com Edge e Playwright 1.58.0. Sem Python disponível
para a CLI, o comando indicou as dependências necessárias e saiu com
código 2 sem gravar mídia.

JPEG e a rota genérica de arquivo têm testes locais. Não foram
verificados ao vivo. Linux, macOS e outros navegadores também não foram
testados nesta prova. Não há suporte a pastas, documentos, compartilhamentos
corporativos, login ou arquivos com download desabilitado.
