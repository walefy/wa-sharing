# WA Sharing: especificação

## Objetivo

App desktop P2P para compartilhar uma tela ou janela com amigos. O mesmo app transmite e assiste. Windows é a prioridade; Linux vem depois. Não há servidor próprio.

Metas, a medir (não são garantias):

- 1080p a 60 fps, com opções de 720p e 30 fps
- até 5 espectadores
- latência abaixo de 300 ms
- pouco impacto nos jogos de quem transmite

## Fluxo

1. Quem transmite escolhe tela ou janela, qualidade e som. O app gera um código de sala.
2. O amigo cola o código. Quem transmite aceita ou recusa a entrada.
3. Relays públicos do Nostr repassam somente os dados de conexão (sinalização), cifrados com uma chave derivada do código da sala.
4. O vídeo vai direto entre os PCs por WebRTC, criptografado. **Nunca passa pelos relays.**
5. Quem foi aceito com "Aceitar sempre" entra nas próximas transmissões sem código e sem pedido.

## Tecnologias

| Parte | Escolha |
|---|---|
| Interface | Tauri, TypeScript e CSS, sem framework |
| Núcleo | Rust + GStreamer |
| Captura | Windows Graphics Capture; PipeWire no Linux |
| Vídeo | H.264 na GPU (NVENC, AMF, Quick Sync; VA-API no Linux), CPU como reserva |
| Áudio | WASAPI ou PipeWire, em Opus |
| Conexão | Relays Nostr (vários ao mesmo tempo) + STUN público |
| Player | Nativo, com decodificação na GPU |

O vídeo é codificado uma vez e enviado a todos. A sinalização fica isolada (`relay/` e `signaling/`). O Cloudflare Tunnel foi abandonado em 29/12/2026: o endereço levou 442 s para funcionar.

## Requisitos

### Captura

- Seletor com abas Janelas e Telas, com miniatura e nome. As miniaturas existem só no Windows, porque no Linux quem mostra as janelas é o sistema. Elas são refeitas quando o usuário volta ao app e nunca saem do PC.
- Janela minimizada, travada ou que o Windows entrega em branco fica com um desenho genérico.
- Ao escolher uma janela, só o conteúdo dela é transmitido, mesmo atrás de outras.
- Janela minimizada: avisar que a transmissão está pausada.
- Janela redimensionada: ajustar sem derrubar. Janela fechada: encerrar.
- Jogo em tela cheia exclusiva pode falhar; orientar a usar janela sem bordas ou a tela toda.
- No Wayland, quem mostra o seletor é o sistema.

### Nitidez

- Cinco níveis de taxa máxima: Normal, Bom, Alto, Extremo e "Você realmente precisa disso?". Em 1080p60 são 10, 20, 30, 40 e 50 Mbps. Nas outras qualidades, o Normal é menor (1080p30: 6,5; 720p60: 6; 720p30: 4) e os níveis são múltiplos dele.
- O app mostra quanto cada pessoa assistindo gasta do upload. O padrão é Normal.
- O nível é um limite: a taxa baixa sozinha quando a internet não aguenta.

### Trocar sem parar

- "Trocar janela ou tela" muda a captura durante a transmissão. A sala, o código e quem assiste continuam.
- O som pode ser ligado, desligado ou trocado de programa ao vivo. Por isso a faixa de som existe sempre, mesmo em silêncio.
- No Linux, o seletor do sistema abre de novo a cada troca de janela.

### Reconexão

- Quando nada chega da rede por 4 s, quem assiste tenta voltar por até 1 minuto, na mesma janela de vídeo e sem pedir entrada de novo.
- Quem transmite libera o lugar de quem ficou 20 s sem dar sinal.
- Só volta sozinho quem prova, com a chave do próprio app, ser a mesma pessoa aceita antes. Sair por vontade própria encerra esse direito, exceto para amigos.
- Funciona quando os dois usam uma versão com este recurso. Com uma versão antiga, a transmissão termina como antes.

### Amigos

- Cada app cria uma identidade: um par de chaves que nunca aparece para os relays.
- "Aceitar sempre" salva a pessoa. Do outro lado, quem transmite aparece em "Seus amigos", com o botão "Assistir". A permissão vale em um sentido só.
- Cada amizade tem uma sala própria, com endereço e chave derivados das duas identidades e do dia. Só os dois conseguem calculá-los.
- Convite, oferta e resposta são assinados. Copiar o nome ou o código de alguém não basta para entrar como amigo.
- Cada lado pode remover o outro. Uma transmissão em andamento não é cortada.

### Atualização

- Ao abrir e a cada 6 horas, o app consulta a última release no GitHub. O pedido não leva dados do usuário.
- Nada é baixado sem o clique em "Atualizar", e a oferta não aparece durante uma transmissão.
- O arquivo é conferido pelo SHA-256 da release e testado com `--self-check` neste PC antes da troca. Se algo falhar, o app continua na versão atual.
- No Windows, os arquivos do usuário na mesma pasta são mantidos. A versão antiga é apagada na abertura seguinte.
- A conferência depende da conta do GitHub: não há assinatura separada.

### Áudio

- Pode ser desligado antes de transmitir. Quem assiste controla o volume.
- Windows: transmitir uma janela envia só o som daquele programa; transmitir a tela envia o som do PC, menos o do Discord, para não devolver a voz da call.
- Linux: o seletor do sistema não informa qual programa foi escolhido, então o app mostra a lista dos programas que estão tocando algo. Ao transmitir uma janela sem escolher um, a transmissão vai sem som.
- Uma call feita no navegador não é reconhecida e pode voltar como eco.
- Som por programa exige Windows 10 versão 2004 ou mais recente. Antes disso, transmitir a tela envia o som do PC todo, e transmitir uma janela vai sem som.
- O microfone nunca é capturado.
- Falha no som não interrompe o vídeo.
- Opus a 128 kbps, somados à taxa do vídeo para cada espectador.
- Versões sem som continuam funcionando com as novas, só com vídeo.

### Diagnóstico

Roda ao abrir, sem travar a interface, e pelo botão "Rodar diagnóstico".

| Área | Verifica |
|---|---|
| Sistema | Versão do sistema, WebView2, arquivos do app |
| Captura | Chegada de frames; no Linux, só o suporte ao abrir |
| Vídeo | Encoder e decoder da GPU, e se aguentam 1080p60 |
| Áudio | Dispositivo de saída e captura por programa |
| Rede | UDP, IPv6, tipo de NAT, CGNAT, acesso aos relays |
| Upload | Espectadores por qualidade; só quando o usuário pedir |

- CGNAT: comparar o IP informado pelo roteador com o IP público. Sem resposta do roteador, mostrar "provável" ou "não foi possível confirmar". CGNAT não significa falha certa.
- "Testar conexão com amigo": tenta a conexão real por código. É o teste definitivo.
- Resultado por item: OK, Atenção ou Problema, com explicação e solução.
- "Copiar relatório" oculta os IPs.
- O teste de desempenho roda na primeira vez e quando a GPU ou o driver mudar.

### Distribuição

- Windows: `.zip` portable, sem instalação nem admin, com o GStreamer incluído.
- Linux: AppImage.
- A identidade e os amigos ficam na pasta de configurações do usuário (`app.washaring.desktop/contacts.json`), e não na do app: quem repassasse a pasta entregaria a própria identidade.
- Instalador é opcional e fica para o final.
- Os dois pacotes são gerados no GitHub Actions a cada tag `v*` e publicados como release.
- O AppImage usa como base o Ubuntu 24.04: precisa de uma distribuição com glibc 2.39 ou mais nova.

### Visual

- Estilo gamer pro, na linha do Opera GX, sem cara de template de IA.
- Fundo ameixa escuro, cantos cortados, Chakra Petch nos títulos e Barlow no texto.
- O usuário escolhe a cor de destaque: Cereja, Laranja, Ciano ou Roxo.
- Textos em português simples.

## Etapas

| # | Entrega | Pronto quando |
|---|---|---|
| 1 | Protótipo Windows: seletor, código de sala, 1 espectador, diagnóstico | 1080p60 estável entre duas redes, com CPU e GPU medidas |
| 2 | Áudio do sistema ou do programa | Som sincronizado e sem eco da call |
| 3 | Até 5 espectadores, com ajuste de qualidade | Um espectador lento não prejudica os outros |
| 4 | Portable Windows | Abre em um PC limpo |
| 5 | AppImage Linux | Transmite e assiste, inclusive com o Windows |

## Riscos

- **NAT/CGNAT:** alguns pares não conectam direto. Saídas: relay (TURN) ou Tailscale.
- **Upload:** em 1080p60, até 10 Mbps por espectador no nível Normal e até 50 no maior, com ajuste automático a partir de 1 Mbps. Como há um só encoder, a taxa segue o espectador com a pior conexão.
- **Relays públicos:** mantidos por terceiros, sem garantia. O app usa 6 ao mesmo tempo e basta 1 em comum. Eles veem os IPs de quem conecta e os horários, mas não o conteúdo nem o código.
- **Código da sala:** quem tem o código participa do mesmo canal cifrado. Ele só deve ser enviado a quem vai assistir.
- **Identidade:** quem copiar o arquivo `contacts.json` se passa pelo dono e entra nas salas dos amigos dele.
- **Privacidade:** participantes podem descobrir o IP uns dos outros.
- **Windows:** captura e encoder precisam ser testados em um PC com Windows.
- **SmartScreen e firewall:** podem mostrar avisos, porque o app não é assinado.

## Fora da primeira versão

Chat, voz, webcam, gravação, controle remoto, contas, salas públicas, celular e instalador.

## Situação atual

Etapas 1 e 2 em andamento.

Testado no Linux (Pop!_OS, Wayland, GPU AMD):

- 1080p60 a 10 Mbps para 2 espectadores no mesmo PC, com um só encoder
- sala por código, local e pela internet: recusa, aceite e vídeo. Sala pronta em cerca de 1 s; do pedido à conexão, 5 a 6 s
- captura real de uma janela pelo seletor do sistema: 1080p60, 8,8% de um núcleo da CPU, sem espectadores
- captura que falha é reaberta sozinha, sem derrubar quem assiste
- abrir, fechar e reabrir o vídeo no app; o player avisa quando a transmissão acaba
- player nativo com decodificação na GPU
- som de um programa escolhido, do PipeWire até quem assiste, e silêncio quando o programa fecha
- som e vídeo com cerca de 10 ms de diferença e 0,12 s de atraso em redes simuladas, inclusive com 2% de perda. A saída de som real acrescenta cerca de 60 ms aos dois
- dois apps completos pelos relays reais: "Aceitar sempre", troca ao vivo sem derrubar quem assiste, volta cerca de 2 s depois que o app de quem transmitia, congelado por 9 s, respondeu de novo, e entrada na sala seguinte só com "Assistir"
- troca de captura em cerca de 0,15 s
- início do som: até a 0.1.6, em algumas transmissões ele não começava e ninguém conseguia entrar. Corrigido, sem repetir em 132 partidas
- 1080p60 a 50 Mbps para 1 espectador, sem perder quadros. Quem entra chega a essa taxa em cerca de 14 s
- nitidez acima do que a rede aguenta, em redes simuladas de 8 a 40 Mbps: a taxa se acomoda abaixo do limite. Ao encostar nele pela primeira vez, a imagem pode parar por até 2 s
- atualização completa: uma cópia marcada como 0.1.4 baixou a 0.1.5 publicada, trocou o arquivo e reabriu
- diagnóstico, menos os itens abaixo

Escrito, mas ainda não testado:

- ajuste automático da taxa entre dois PCs reais. Na v0.1.1, Windows para Linux em redes diferentes conectou, mas com atraso enorme. Em redes simuladas com 8 Mbps de envio, ou com 2% de perda, a v0.1.1 trava e a nova fica perto de 0,12 s de atraso
- placa de vídeo no Windows: em um PC com RTX 4060, até a v0.1.2 o app caía no x264, porque passava ao NVENC uma opção inexistente. Corrigido, falta confirmar nesse PC
- miniaturas no seletor em um PC com Windows. No Wine, com janelas de teste, as cores e a posição saíram certas, inclusive com a janela atrás de outra
- atualização no Windows: a verificação do pacote no GitHub Actions troca os arquivos com o app em uso
- nitidez acima de 10 Mbps no Windows e entre dois PCs
- troca de janela ao vivo e reconexão no Windows, e reconexão entre dois PCs em redes diferentes
- exclusão do Discord no Windows: até a 0.1.5 o app podia excluir um processo auxiliar no lugar do principal, e a voz da call vazava. Corrigido, falta confirmar em um PC com Windows
- som no Windows: captura por programa, exclusão do Discord e reprodução
- som entre dois PCs reais e durante uma call
- captura de uma janela real mudando de tamanho, depois da correção (a falha foi reproduzida e corrigida em teste automático)
- no Windows: captura, codificação na placa de vídeo, transmitir e assistir. No GitHub Actions, sem placa de vídeo, o pacote abriu a janela e codificou pelo processador
- transmitir e assistir pelo AppImage: ele abre e usa a placa de vídeo neste PC, e passa na autoverificação no Ubuntu 24.04 e no Fedora 45

Falta na etapa 1:

- aviso de janela minimizada
- reduzir os 5 a 6 s entre o pedido e a conexão
- medir GPU e latência, e a CPU com espectadores
- captura no Linux sem passar pela memória comum (por DMABuf, o COSMIC falha com "error alloc buffers")
- diagnóstico: teste de upload, "Testar conexão com amigo" e guardar o resultado do teste de vídeo
