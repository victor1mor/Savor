# Savor

O Savor é um baixador de mídia em Rust.
Ele salva vídeos, imagens e áudios públicos a partir de um link.
Também aceita links diretos HTTP e HTTPS e transmissões HLS e DASH sem DRM.

## Instalação

Com o código do Savor no computador, instale o Rust pelo [rustup](https://rustup.rs/).
O projeto usa Rust 1.100.1 e precisa de um compilador C.
Para combinar áudio e vídeo separados, instale o [FFmpeg](https://ffmpeg.org/download.html)
e deixe `ffmpeg` e `ffprobe` disponíveis no `PATH`.

Na raiz do projeto, execute este comando.

```sh
cargo install --locked --path crates/savor-cli
```

Confira a instalação com `savor-cli --version`.
Se usar um pacote de binários, extraia o arquivo correspondente ao seu sistema
e coloque a pasta do executável no `PATH`. O serviço `savor-daemon` é opcional.

## Primeiro download

Este exemplo baixa um emoji público do Discord para a pasta `midia`.

```sh
savor-cli download "https://cdn.discordapp.com/emojis/1000632669622767686.png" -o midia
```

Troque o link por outro que você tenha autorização para baixar.
Use `savor-cli download --help` para ver as opções de formato e de saída.

Por padrão, o Savor busca a maior qualidade disponível para download.
Ele compara a resolução das imagens e dos vídeos pela quantidade de pixels.
Entre vídeos de mesma resolução e entre faixas de áudio, prioriza a maior taxa de bits informada.
Use `--format worst` para baixar em qualidade menor ou `--format audio` para salvar só o áudio.

Quando o site oferece imagem e som separados, o Savor usa o FFmpeg para juntá-los.
Se as melhores faixas vierem em formatos diferentes, o resultado pode ser um MKV sem recompressão.
Sem as ferramentas necessárias, ele procura um arquivo com as duas faixas.
Se a junção for indispensável, o comando retorna código 8 e informa o que falta.

Ao concluir, o Savor remove os temporários do download.
A pasta `.savor-staging` desaparece quando fica vazia.
Se o download falhar, guarde os arquivos parciais para uma possível retomada.

## Sites suportados

O Savor aceita mídia pública nos 29 sites abaixo.
A disponibilidade depende da região, do conteúdo e de mudanças em cada site.

| Tipo de conteúdo | Sites com download verificado |
| --- | --- |
| Vídeos e transmissões | YouTube, TikTok, Twitch, Vimeo e Kwai |
| Publicações e galerias | Instagram, Facebook, Pinterest, Tumblr e Reddit |
| Fotos e GIFs | Flickr, Imgur e Giphy |
| Vídeos, lives e playlists públicas | Dailymotion e Odysee |
| Vídeos, partes, favoritos, coleções e lives públicas | Bilibili |
| Vídeos, Shorts e lives públicas | Rumble |
| Fotos, galerias e vídeos de publicações públicas | Bluesky |
| Fotos e vídeos de publicações individuais | VSCO |
| Áudio | SoundCloud e episódios públicos do Apple Podcasts |
| Vídeos do Spotlight e stories ativas de perfis públicos | Snapchat |
| Vídeos, fotos, galerias e GIFs de publicações públicas | X (Twitter) |
| Trailers da loja | Steam |
| Mensagens e mídia pública | Telegram em canais públicos e Discord por link de mídia |
| Arquivos de mídia compartilhados por link público | Google Drive e Dropbox |
| Fotos e vídeos originais por link público individual | OneDrive pessoal |

No **Bilibili**, use o link público da coleção ou da lista de favoritos
para baixar todos os vídeos disponíveis com um único comando.
O link de um vídeo baixa todas as partes dessa publicação.
Para escolher apenas a segunda parte, por exemplo, use `?p=2`.

```powershell
savor-cli download "<link público da coleção do Bilibili>" -o midia --format best
savor-cli download "<link da live do Bilibili>" -o midia --live-duration 60
```

Em `space.bilibili.com`, os links de coleção aceitos têm o formato
`/<espaço>/lists/<id>?type=season` ou `/<espaço>/channel/collectiondetail?sid=<id>`.
Com `--format best`, o Savor escolhe a melhor qualidade com áudio entre
as faixas DASH disponíveis e o MP4 progressivo. Ele lê a resolução do arquivo.
Para lives, grava HLS com vídeo AVC e áudio.
Séries, conteúdo que exige login e DRM ficam de fora.
[Veja as provas e os limites do Bilibili](docs/provas/bilibili.md).

No **Rumble**, use o link público de um vídeo, Short, player incorporado ou live.
O Savor baixa vídeos em MP4 com áudio e grava lives em HLS.
Se a melhor opção vier em WebM, o Savor avisa e interrompe o download
para evitar uma redução de qualidade.

**Playlists do Rumble ainda não são suportadas.** Use o link de cada vídeo.

```powershell
savor-cli download "<link do vídeo do Rumble>" -o midia --format best
savor-cli download "<link da live do Rumble>" -o midia --live-duration 60
```

Para retomar uma live, o último trecho gravado precisa continuar disponível
na transmissão. [Veja as provas e os limites do Rumble](docs/provas/rumble.md).

No **Odysee**, use o link público do vídeo, da transmissão ou da playlist.
O Savor baixa o MP4 original com H.264 e AAC. Para lives, seleciona a melhor
variante HLS com áudio integrado e grava em segmentos inteiros.

```powershell
savor-cli download "<link da playlist do Odysee>" -o midia --format best
savor-cli download "<link da live do Odysee>" -o midia --live-duration 60
```

A fila informa as posições indisponíveis. Se o Odysee limitar os pedidos
ao preparar um vídeo, a fila interrompe a lista e indica onde parou.
[Veja as provas e os limites do Odysee](docs/provas/odysee.md).

No **Bluesky**, copie o link de uma publicação pública e use
`savor-cli download "<link da publicação>" -o midia`.
O Savor baixa os arquivos originais e mantém a ordem das fotos.
O selo LIVE leva a outro serviço. Listas de perfis e feeds ficam fora do suporte.
[Veja os testes e os limites do Bluesky](docs/provas/bluesky.md).

No **Dailymotion**, cole o link do vídeo, da live ou da playlist pública.
O Savor escolhe a maior qualidade disponível para cada item.
Nas playlists, percorre todas as páginas e avisa quais vídeos ficaram indisponíveis.
Se o site omitir os identificadores, o aviso mostra quantos vídeos ficaram de fora.
Também aceita links de vídeo `dai.ly` e de incorporação.

```powershell
savor-cli download https://www.dailymotion.com/playlist/x30ugd -o saida
savor-cli download https://www.dailymotion.com/video/x9rji6o -o saida --live-duration 60
```

Para gravar até pressionar Ctrl+C, omita `--live-duration`.
A duração pode variar porque a gravação usa segmentos inteiros.
Instale FFmpeg e ffprobe para juntar áudio e vídeo separados.
[Veja a prova e os limites](docs/provas/dailymotion.md).

**Reddit** exigiu uma sessão legítima da própria conta no ambiente testado.
Links para pastas, perfis inteiros ou canais completos ficam fora desta lista.

No **OneDrive pessoal**, use o link curto `1drv.ms` de uma foto ou de um vídeo com download permitido.
Se o visualizador recusar o pedido direto com HTTP 403, o Savor abre um navegador em sessão isolada, sem login, e usa o botão oficial de download.
Só o OneDrive precisa desse recurso.
Para ativá-lo, tenha Python 3.11 ou superior no `PATH` e instale o Playwright com `python -m pip install playwright` no Windows ou `python3 -m pip install playwright` no Linux e no macOS.
Use o Edge, o Chrome ou o Chromium instalado pelo Playwright.
Veja as [instruções de instalação e os limites do OneDrive](docs/extractors/onedrive-publico.md).

No VSCO, use o link de uma publicação pública. O site pode exigir uma verificação de acesso e recusar o pedido.
As stories do Snapchat expiram em 24 horas.
O Savor recusa episódios exclusivos de assinantes do Apple Podcasts com código 4.

Consulte [os detalhes por site](docs/extractors/HEALTH.md) ou execute
`savor-cli extractor health --json`.
O [roteiro de plataformas](docs/especificacao/30_ROADMAP_100_SITES.md) também inclui planos futuros.

## Limites e uso responsável

O Savor não contorna login, assinaturas ou DRM.
Conteúdo privado, pago ou protegido fica fora do suporte.
Spotify e Deezer aparecem nos testes de recusa por DRM e não oferecem download.

Baixe apenas conteúdo próprio ou autorizado.
Respeite os direitos dos autores e os termos de cada serviço.
Não compartilhe dados de acesso em relatórios de erro.

## Documentação

- [Histórico de mudanças](CHANGELOG.md)
- [Guia de operação](docs/especificacao/37_RUNBOOK_OPERACIONAL.md)
- [Especificações técnicas](docs/especificacao/)
- [Contribuições](CONTRIBUTING.md) e [segurança](SECURITY.md)
- Licenças [MIT](LICENSE-MIT) e [Apache 2.0](LICENSE-APACHE), à sua escolha.
