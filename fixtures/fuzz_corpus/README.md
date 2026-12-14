# Corpus de Fuzzing para Parsers do Savor

Este diretório contém amostras de corpus com casos extremos, inputs malformados, caracteres não-ASCII, sequências recursivas e valores de borda para testes de robustez e fuzzing contínuo dos parsers do Savor.

## Categorias de Corpus
- `netscape/`: Cookies com valores extremos, timestamps inválidos, separadores corrompidos e formatos híbridos.
- `hls/`: Playlists M3U8 com tags inválidas, quebras de linha mistas, valores de duração com overflow e árvores de mídia complexas.
- `dash/`: Manifestos XML MPD com estruturas truncadas, entidades corrompidas, namespaces malformados e timelines densas.
- `templates/`: Expressões de template com chaves aninhadas, caracteres especiais e missing closing braces.
