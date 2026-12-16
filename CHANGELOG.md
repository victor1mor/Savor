# Histórico de mudanças do Savor

## [0.8.0]

- O Savor agora baixa vídeos e partes do Bilibili e grava lives públicas com áudio. Use um único link para baixar uma coleção ou lista de favoritos pública.

## [0.7.0]

- O Savor agora baixa vídeos e Shorts públicos do Rumble e grava lives com áudio. Para playlists do Rumble, use o link de cada vídeo.
- Ao retomar uma live HLS compatível, o Savor preserva o trecho já gravado e verifica se a transmissão ainda permite a continuação.

## [0.6.0]

- O Savor agora baixa vídeos originais e grava lives públicas do Odysee. Em playlists públicas, mantém a ordem e avisa sobre itens indisponíveis.

## [0.5.0]

- O Savor agora baixa fotos, galerias e vídeos originais de publicações públicas do Bluesky.

## [0.4.0]

- O Savor agora baixa vídeos e playlists públicas do Dailymotion e grava lives na maior qualidade disponível. As playlists seguem até a última página, com aviso sobre vídeos indisponíveis. Use `--live-duration` para definir a duração em segundos.

## [0.3.0]

- O Savor agora baixa fotos e vídeos originais de links públicos individuais do OneDrive pessoal. Se o visualizador recusar o acesso direto, o Savor usa o botão oficial em um navegador isolado, sem login. Veja [como preparar o navegador](docs/extractors/onedrive-publico.md).

## [0.2.0]

- O Savor agora baixa fotos e vídeos de publicações públicas individuais do VSCO na maior qualidade oferecida pela página.
- A seleção padrão agora prioriza a resolução e a taxa de bits. Com FFmpeg, o Savor pode juntar vídeo e áudio HLS de qualidade superior à do arquivo direto.

## [0.1.1]

- O Savor combina as faixas de vídeo e áudio ao usar `--format worst` em uma fonte que as fornece separadamente.
- Sem `ffmpeg` ou `ffprobe`, o Savor procura um arquivo com imagem e som integrados. Quando a junção é indispensável, informa o que falta e retorna código 8.
- Transmissões com listas HLS separadas seguem a mesma regra. A opção `--format audio` continua disponível para baixar apenas o som.
- O CI voltou a validar o Windows ARM64 e o macOS em processadores Intel e Apple Silicon. O servidor HTTP de testes aguarda os cabeçalhos completos antes de responder.

## [0.1.0]

- Downloads de mídia por link direto, HLS e DASH sem DRM.
- Download de mídia pública em 22 sites, incluindo YouTube, X, Snapchat, Apple Podcasts e SoundCloud. Consulte a [lista completa](README.md#sites-suportados).
- O Snapchat reconhece stories ativas no novo formato de página e mantém a leitura do formato anterior. O vídeo de referência do X voltou a responder e o teste de recusa do Apple Podcasts usa um episódio exclusivo de assinantes.
- A verificação de vídeos DASH do Facebook compara o codec do arquivo com o formato selecionado, inclusive quando um Reel passa de VP9 para AV1.
- A conexão com as páginas públicas em `www.tumblr.com` exige TLS 1.3 para evitar o encerramento antes da resposta HTTP.
- Spotify e Deezer recusam conteúdo protegido por DRM.
- O download direto pela biblioteca agora remove os temporários após o sucesso. Uma falha pode manter os arquivos para retomada.
- Empacotamento da CLI e do daemon para Windows e Linux em x86_64 e macOS em Apple Silicon, com hashes SHA-256.

## [0.1.0-beta.1] Prévia de desenvolvimento

Em agosto de 2026, os primeiros testes cobriram a transferência por HTTP, HLS e DASH,
o armazenamento local e a retomada. Essa prévia não teve publicação oficial.
