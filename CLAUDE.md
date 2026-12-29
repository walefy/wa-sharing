# WA Sharing

App desktop P2P de compartilhamento de tela. Leia `SPEC.md` antes de mudar comportamento ou arquitetura, e atualize-a quando uma decisão ou a situação do projeto mudar.

## Ferramentas

- Linguagens são gerenciadas pelo asdf. Para configurar uma, rode `asdf set <linguagem> <versão>` nesta pasta. Não edite `.tool-versions` à mão nem mude a versão global.
- `npm run dev`: interface em http://localhost:1420
- `npm run build`: checa os tipos e gera `dist/`
- `npx tauri dev`: app completo. `WA_TEST=1` inclui uma "Imagem de teste" em Telas, que dispensa o seletor do sistema
- `cargo test internet_room -- --ignored`: sala completa pelos relays reais. `cargo test public_relays -- --ignored --nocapture`: mede cada relay
- `cargo test --workspace` em `src-tauri/`: inclui transmissões reais de teste e usa a GPU
- Pacotes de sistema (Ubuntu/Pop!_OS): `libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev gstreamer1.0-nice`

## Código

- `src/backend.ts`: contrato entre interface e núcleo; no navegador usa dados de demonstração
- `src/main.ts`: telas e eventos
- `src/style.css`: visual
- `src-tauri/media/`: encoder, WebRTC e player, sem depender do Tauri
- `src-tauri/src/relay.rs`: canal cifrado pelos relays e código da sala
- `src-tauri/src/signaling.rs`: pedido, aceite e troca dos dados de conexão
- `src-tauri/src/capture.rs`: telas e janelas por sistema
- `src-tauri/src/diagnose.rs`: verificações; nunca inclui IPs nos resultados
- `src-tauri/src/player_window.rs`: janela do vídeo

## Regras

- O nome do app é **WA Sharing**.
- No Wayland, usar `gtkwaylandsink`. O `gtkglsink` quebra o OpenGL da interface depois que o vídeo é fechado.
- "Parar transmissão" chama `Host::stop()`: a captura para na hora, sem depender de quem ainda segura uma referência.
- Nada de instalar programas extras: tudo o que o app usa vem dentro dele.
- Na lista de relays, só somar ou trocar aos poucos: versões diferentes do app precisam de ao menos um em comum.
- O `vapostproc` precisa de uma allocation query a cada tamanho novo (`renegotiate_on_resize`), senão o vídeo trava quando a janela diminui.
- Cores: o VA-API codifica com `colorimetry=2:3:7:1` e o Wayland recebe RGB (`to_rgb`). Mudar um lado sem o outro lava ou escurece a imagem; o teste `colors_survive_the_trip` cobre a ida e volta.
- A versão da crate `gtk` precisa ser a mesma que o Tauri usa, senão o Cargo recua o Tauri para uma versão quebrada.
- O vídeo nunca passa pelos relays, que servem só para sinalização.
- Codificar uma vez e enviar a todos; nunca um encoder por espectador.
- Escapar com `esc()` todo texto externo (títulos de janelas, nomes, códigos) antes de pôr no HTML.
- Dados de demonstração devem aparecer identificados na interface.
- Textos da interface em português simples. Visual gamer pro, sem cara de template de IA.
- Windows é a prioridade. Não declare algo como funcionando no Windows sem teste em um PC com Windows.
