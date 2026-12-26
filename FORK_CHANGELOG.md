# Fork Changelog

## 0.5.0-fork.1

- Mantém a barra do Smooth sempre visível durante o Desktop Peek (hover) e ao clicar na bubble de Wallpaper para mostrar/restaurar a área de trabalho, substituindo `IShellDispatch4::ToggleDesktop()` por minimização/restauração controlada via `EnumWindows` que exclui explicitamente o processo do Smooth e janelas do sistema.
- Preserva a ordem Z das janelas ao restaurar e mantém o estado de toggle consistente caso o usuário feche, abra ou restaure janelas manualmente durante o modo Desktop Peek.
- Isola as customizações do fork em módulos dedicados (`desktop_peek.rs`, `media_match.rs`, `fork.rs`) e adiciona suporte a revisões `-fork.N` (`FORK_REV`) e `SMOOTH_REPO` em build-time para manter o auto-updater e o sync com `fursonek/smooth` sem conflitos.
