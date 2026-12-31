# Desenvolvimento

O WA Sharing é feito com [Tauri](https://tauri.app), Rust, TypeScript e [GStreamer](https://gstreamer.freedesktop.org). As versões do Rust e do Node estão em [.tool-versions](../.tool-versions).

## Rodar

No Ubuntu ou Pop!_OS, instale antes os [pré-requisitos do Tauri](https://tauri.app/start/prerequisites/) e o GStreamer:

```bash
sudo apt install libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev gstreamer1.0-nice
```

Depois:

```bash
npm install
npx tauri dev
```

## Comandos

| Comando | Para quê |
|---|---|
| `npm run dev` | Só a interface, no navegador, com dados de demonstração |
| `npm run build` | Checa os tipos e gera a interface |
| `cargo test --workspace -- --test-threads=1` | Testes, a partir de `src-tauri/`. Usam a placa de vídeo |
| `docker build -f packaging/linux/Dockerfile --output release .` | Gera o AppImage |

Uma tag `v*` gera os pacotes de Windows e Linux no GitHub Actions e publica a release.

## Entender o projeto

- [SPEC.md](../SPEC.md): o que o app faz, decisões, riscos e o que já foi testado
- [CLAUDE.md](../CLAUDE.md): organização do código, regras e contornos técnicos
