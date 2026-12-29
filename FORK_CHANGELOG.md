# Fork Changelog

## 0.7.1-fork.1

- Ativa o Aero Peek nas previews de janelas e na área de trabalho por padrão (`bar.peek = true`).
- Corrige o Aero Peek (`DwmpActivateLivePreview`) para usar `GetShellWindow()` no Desktop Peek, rastrear o modo ativo ao encerrar o preview e fazer fallback automático caso o DWM recuse `keep_topmost`.
- Elimina o piscar das janelas ao clicar em um card de preview ou na bubble de Wallpaper enquanto o Aero Peek está ativo.
- Corrige a verificação de desktop virtual para que apps da Microsoft Store / UWP minimizados no desktop atual também funcionem no Aero Peek.

## 0.6.0-fork.3

- Faz o ícone de rede na barra e nas Configurações Rápidas trocar para o glifo nativo de offline (`Segoe Fluent Icons` globo cortado) sempre que não houver acesso à internet — inclusive com cabo Ethernet plugado ao roteador quando a internet do provedor cai.
- Adiciona uma sonda TCP leve em segundo plano (`net_probe.rs`, com fallback em múltiplos endpoints e respeito automático a proxies corporativos/portais cativos) para detectar queda e retorno da internet em poucos segundos mesmo quando o NCSI do Windows demora a atualizar.

## 0.6.0-fork.2

- Adiciona Aero Peek (live preview em tela cheia) ao passar o mouse sobre os cards de pré-visualização de janelas abertos a partir dos ícones da barra de tarefas, mantendo a barra do Smooth e o popup de previews visíveis por cima e trocando instantaneamente entre janelas irmãs sem piscar.

## 0.6.0-fork.1

- Corrige o clique no card de mídia para restaurar e abrir players minimizados na bandeja do sistema (tray), como Spotify (Desktop ou Microsoft Store), Tidal, Deezer e players portáteis, identificando o app instalado pelo nome do executável/AUMID ou pelo ícone ativo na bandeja.

## 0.5.0-fork.3

- Mantém o hook da tecla Windows ativo durante "Sair da frente em jogos" para que apertar `Win` em jogos borderless/tela cheia abra o Smooth (e não a barra de tarefas comum do Windows), mantendo a barra, notificações e animações ocultas enquanto o jogo está em foco.
- Evita que a barra do Smooth apareça sobreposta à barra de tarefas comum caso o Menu Iniciar/Pesquisa do Windows seja aberto por fora (por exemplo, a partir de um jogo rodando como Administrador), ocultando a barra do Windows novamente assim que o Iniciar fechar.

## 0.5.0-fork.2

- Adiciona tradução completa em Português para toda a interface, datas, plurais, separador decimal e busca de cidades do clima, com detecção automática do idioma do Windows e fallback seguro para inglês em novas strings do upstream.
- Substitui o seletor segmentado de idioma nas Configurações por um menu dropdown em vidro seguindo o design do Smooth, com indicador visual do idioma ativo.

## 0.5.0-fork.1

- Mantém a barra do Smooth sempre visível durante o Desktop Peek (hover) e ao clicar na bubble de Wallpaper para mostrar/restaurar a área de trabalho, substituindo `IShellDispatch4::ToggleDesktop()` por minimização/restauração controlada via `EnumWindows` que exclui explicitamente o processo do Smooth e janelas do sistema.
- Preserva a ordem Z das janelas ao restaurar e mantém o estado de toggle consistente caso o usuário feche, abra ou restaure janelas manualmente durante o modo Desktop Peek.
- Isola as customizações do fork em módulos dedicados (`desktop_peek.rs`, `media_match.rs`, `fork.rs`) e adiciona suporte a revisões `-fork.N` (`FORK_REV`) e `SMOOTH_REPO` em build-time para manter o auto-updater e o sync com `fursonek/smooth` sem conflitos.
