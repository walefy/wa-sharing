# WA Sharing

App desktop P2P de compartilhamento de tela. Leia `SPEC.md` antes de mudar comportamento ou arquitetura, e atualize-a quando uma decisão ou a situação do projeto mudar.

## Ferramentas

- Linguagens são gerenciadas pelo asdf. Para configurar uma, rode `asdf set <linguagem> <versão>` nesta pasta. Não edite `.tool-versions` à mão nem mude a versão global.
- `npm run dev`: interface em http://localhost:1420
- `npm run build`: checa os tipos e gera `dist/`
- `npx tauri dev`: app completo. `WA_TEST=1` inclui uma "Imagem de teste" em Telas, que dispensa o seletor do sistema
- `cargo test sound::linux -- --ignored`: captura o som de um programa real pelo PipeWire. Toca um tom muito baixo
- `cargo test internet_room -- --ignored`: sala completa pelos relays reais. `cargo test public_relays -- --ignored --nocapture`: mede cada relay
- `cargo test -p wa-media -- --ignored`: confere pela internet os servidores STUN e o endereço público enviado ao amigo
- `cargo test --workspace -- --test-threads=1` em `src-tauri/`: inclui transmissões reais de teste e usa a GPU. Em paralelo, os testes disputam a placa e alguns falham
- Pacotes de sistema (Ubuntu/Pop!_OS): `libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev gstreamer1.0-nice`

## Pacotes

- `.github/workflows/build.yml`: uma tag `v*` gera Linux e Windows e publica a release. Rodar o workflow à mão gera os arquivos sem publicar.
- Linux no próprio PC: `docker build -f packaging/linux/Dockerfile --output release .`
- `WA Sharing --install-package <arquivo>`: troca o app pelo pacote indicado, como na atualização. A verificação do Windows usa este comando.
- `WA Sharing --self-check`: confere os componentes, codifica e decodifica um vídeo curto. Os dois pacotes passam por ele antes da release.
- Elemento novo do GStreamer entra também em `packaging/*/package.*` e em `diagnose/system.rs`.
- Versões do Rust e do Node ficam em `.tool-versions` e se repetem no `Dockerfile` e no workflow.
- `libva`, `libwayland` e PipeWire do AppImage vêm do sistema: drivers e serviços dependem da versão instalada. `usr/lib/fallback` guarda cópias usadas só quando o sistema não tem a biblioteca.

## Código

Interface (`src/`):

- `backend/`: contrato com o núcleo (`types.ts`), versão real (`native.ts`) e de demonstração no navegador (`demo.ts`)
- `quality.ts`: níveis de nitidez e a taxa de cada um
- `platform.ts`: em qual sistema o app está, para textos que mudam entre Windows e Linux
- `thumbnails.ts`: carrega as miniaturas uma a uma, sem atrasar a lista
- `friends.ts`: amigos salvos; `update.ts`: atualização do app
- `state.ts`: estado; `actions.ts`: o que muda o estado; `events.ts`: cliques e campos; `render.ts`: desenha a tela
- `views/`: HTML de cada tela; `styles/`: visual de cada tela

App (`src-tauri/src/`):

- `share.rs` e `watch.rs`: comandos de transmitir e de assistir; `watch/follow.rs`: percebe a queda e volta à sala; `state.rs`: estado do app
- `identity.rs`: chaves e assinaturas; `contacts.rs`: amigos salvos; `friends.rs`: comandos dos amigos
- `update/`: `release.rs` consulta e baixa; `linux.rs` e `windows.rs` trocam os arquivos; `swap.rs` desfaz a troca se algo falhar
- `relay/`: canal cifrado pelos relays e código da sala
- `signaling/`: lado de quem transmite (`room.rs`, `admission.rs`, `guests.rs`) e de quem assiste (`entry.rs`); `proof.rs`: assinaturas da entrada
- `sound/`: de quais programas capturar o som, um arquivo por sistema
- `diagnose/`: verificações; nunca inclui IPs nos resultados
- `capture/` e `player_window/`: um arquivo por sistema; `capture/windows/thumbnail.rs`: miniaturas do seletor

Vídeo (`src-tauri/media/src/`), sem depender do Tauri:

- `host.rs` e `host/`: captura, encoder e espectadores; `host/sound.rs`: mistura e codifica o som; `host/track.rs`: envia vídeo ou som a um espectador
- `player.rs`: quem assiste; `player/sound.rs`: toca o som; `player/recovery.rs`: pede de novo a imagem completa
- `arrivals.rs`: há quanto tempo nada chega da rede
- `codecs.rs`: escolha de encoder e decoder; `webrtc.rs`: negociação; `stun.rs`: endereço público; `congestion.rs`: cálculo da taxa; `host/bitrate.rs`: aplica a taxa no encoder; `host/pacing.rs`: espalha os pacotes de cada quadro

## Estilo

- Sem comentários no código: nomes de funções, variáveis e constantes explicam. O motivo de um contorno técnico vai em "Regras" ou "Contornos".
- Arquivos e funções pequenos, um assunto por arquivo, uma instrução por linha.
- Formatar com `cargo fmt --all` em `src-tauri/` e `npx prettier@3 --print-width 110 --write "src/**/*.{ts,css}"`.
- Commits sem linha de coautor.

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
- STUN: o `webrtcbin` pergunta no formato antigo (RFC 3489), que `stun.cloudflare.com` ignora. Servidor novo em `stun.rs` só entra se passar em `every_server_answers`, e precisa ser definido antes da negociação. Sem ele, amigos em redes diferentes não conectam.
- A taxa do vídeo se ajusta sozinha pelos relatórios de rede (TWCC). Voltar a uma taxa fixa faz o vídeo se acumular no roteador e atrasar vários segundos.
- O vídeo é sempre a primeira faixa da oferta e o som a segunda: `accept_network_reports` e `send_only` contam com isso.
- Som só vai para quem envia `hears_sound` ao pedir entrada. As versões até a 0.1.3 não recebem nem o vídeo se houver som na oferta.
- Transmitir uma janela nunca pode cair no som do PC todo, nem uma captura de som cair no microfone.
- Campo novo em `relay::Body` precisa de `#[serde(default)]`, e uma variante nova só pode ser enviada a quem mandou `guest`: as versões até a 0.1.5 ignoram o que não conhecem.
- Quem tem identidade só entra com a resposta assinada. Sem isso, outra pessoa com o código tomaria o lugar de um amigo.
- Nomes dos arquivos da release e o formato do `.zip` não podem mudar: as versões instaladas procuram por eles para se atualizar.
- Codificar uma vez e enviar a todos; nunca um encoder por espectador.
- Escapar com `esc()` todo texto externo (títulos de janelas, nomes, códigos) antes de pôr no HTML.
- Dados de demonstração devem aparecer identificados na interface.
- Textos da interface em português simples. Visual gamer pro, sem cara de template de IA.
- Windows é a prioridade. Não declare algo como funcionando no Windows sem teste em um PC com Windows.

## Contornos

Cada item parece dispensável no código, mas removê-lo traz um defeito de volta.

- `pipewiresrc ... ! video/x-raw`: por DMABuf, o COSMIC falha com "error alloc buffers". `keepalive-time` existe porque uma tela parada não gera quadros.
- `drop_stale_frames`: ao redimensionar, o `pipewiresrc` pode reenviar um quadro do tamanho antigo, e convertê-lo derruba a pipeline. Com recorte, a imagem pode ser maior que o formato anunciado.
- `turn_end_into_restart`: um EOS da captura encerraria o encoder de vez.
- `Supervisor`: uma falha pode gerar dois erros, e o segundo vem de uma captura já retirada, por isso é ignorado.
- `bus::shut_down`: `set_state(Null)` esvazia o bus; a pausa curta deixa a thread ver o aviso de parada.
- `player_window`: fechar só esconde a janela, que é destruída depois que o vídeo para. O vídeo só aparece quando chega o formato, porque antes disso o tamanho dele é zero.
- `watch::shut_down` usa outra thread: parar a pipeline na principal trava o GTK.
- `Host::offer` registra o espectador antes de esperar, para `remove` limpar tudo em caso de erro.
- `supported_options`: as opções dos encoders mudam com a versão do GStreamer e com a placa, e uma opção desconhecida descarta o encoder inteiro. Confira os nomes no código-fonte da versão do pacote: o GitHub Actions não tem placa de vídeo para testar.
- `accept_network_reports`: o `webrtcbin` de quem assiste omite a extensão na resposta, e sem ela os relatórios de rede não chegam.
- `request-aux-sender`: é o único ponto em que os relatórios aparecem; o `rtpfunnel` os barra antes de chegarem ao payloader.
- `spread_packets`: enviar um quadro de uma vez estoura a fila da rede acima de uns 20 Mbps, e a perda aparece sem o atraso subir. O `identity` está ali para separar as listas de pacotes.
- `has_standing_queue`: reage a uma fila pequena que não some. Esperar um atraso maior deixa os pacotes se perderem antes.
- `ask_again_for_a_full_image`: o `rtph264depay` pede uma vez só. Se o pedido ou a imagem se perde, o vídeo fica parado até a próxima imagem completa.
- `drop_until_connected`: sem isso, quem entra recebe uns 3 s de vídeo acumulado e começa atrasado.
- `request_only_missing_packets`: com `rtx-next-seqnum` ligado, uma pausa na captura é tratada como perda e o vídeo trava.
- `show_late_frames`: por padrão, a saída de vídeo descarta quadros atrasados e a imagem congela.
- `audiotestsrc wave=silence` na entrada do misturador: mantém o som fluindo quando nada toca. Sem ele, a oferta para o espectador fica esperando.
- `ignore_silent_inputs_once_started`: com `ignore-inactive-pads` ligado desde o início, o misturador às vezes encerra antes de o relógio começar, e ninguém consegue entrar na sala. Só o segundo bloco da fonte de silêncio garante que ele já recebeu som.
- `main_call_process`: o Discord abre processos auxiliares com outros nomes. O principal é o que tem mais descendentes, e só a exclusão dele alcança o processo que toca a voz.
- `node.dont-reconnect` e `node.dont-fallback`: sem eles, o PipeWire pode ligar a captura ao microfone quando o programa fecha.
- `use-inband-fec` no `opusdec` fica desligado: acrescenta 120 ms de atraso ao vídeo e ao som.
- `sound::Failures`: erro numa captura de som só a desliga. Fora dali, um erro na pipeline é tratado como falha do encoder.
- `use_clock(SystemClock)`: sem isso, a placa de som passa a ditar o relógio do vídeo.
- `thumbnail::of_window` pula janelas travadas: o `PrintWindow` espera a resposta da janela e ficaria preso junto com ela.
- `is_single_color`: alguns programas entregam uma imagem toda preta, e o desenho genérico informa mais.
- `Player::start_new_connection` troca só o `webrtcbin` e o decodificador. A saída de vídeo continua a mesma, e com ela a janela aberta.
- `Arrivals`: o `webrtcbin` não avisa quando a rede cai. O silêncio serve de sinal porque o som é enviado sempre, mesmo mudo.
- `from_hex` exige o tamanho exato: a `k256` entra em pânico com uma chave curta, e ela vem da rede.
- `swap` move arquivo por arquivo: o Windows deixa renomear uma DLL em uso, mas não a pasta dela.
- `update::start` muda a pasta de trabalho: dentro da pasta do AppImage antigo, ele não seria desmontado.
- `refreshLive` atualiza só os números da tela ao vivo: redesenhar tudo fecharia a lista de programas.
- `relay::Envelope`: o campo se chama `n` na rede. Mudar isso, o assunto ou a chave impede versões diferentes de se conectarem.
