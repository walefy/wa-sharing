use super::{Source, SourceKind};
use anyhow::{Context, Result, bail};
use ashpd::desktop::{
    PersistMode, Session,
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use std::os::fd::{AsRawFd, OwnedFd};

const WINDOW_PICKER: &str = "portal-window";
const SCREEN_PICKER: &str = "portal-screen";
const TEST_IMAGE: &str = "test";
const TEST_IMAGE_PIPELINE: &str = "videotestsrc is-live=true pattern=ball \
                                   ! video/x-raw,format=BGRA,width=1600,height=900,framerate=60/1";
const NOTHING_CHOSEN: &str = "Nenhuma janela ou tela foi escolhida.";

pub fn sources() -> Vec<Source> {
    let mut sources = vec![
        source(
            WINDOW_PICKER,
            SourceKind::Window,
            "Escolher janela",
            "O sistema abre o seletor",
        ),
        source(
            SCREEN_PICKER,
            SourceKind::Screen,
            "Escolher tela",
            "O sistema abre o seletor",
        ),
    ];
    if test_image_enabled() {
        sources.push(source(
            TEST_IMAGE,
            SourceKind::Screen,
            "Imagem de teste",
            "Só em desenvolvimento",
        ));
    }
    sources
}

pub fn thumbnail(_source: &str) -> Option<Vec<u8>> {
    None
}

fn source(id: &str, kind: SourceKind, title: &str, detail: &str) -> Source {
    Source {
        id: id.into(),
        kind,
        title: title.into(),
        detail: detail.into(),
    }
}

fn test_image_enabled() -> bool {
    cfg!(debug_assertions) && std::env::var_os("WA_TEST").is_some()
}

struct Portal {
    session: Session<Screencast>,
    _pipewire: OwnedFd,
}

pub struct Capture {
    pub description: String,
    portal: Option<Portal>,
}

impl Capture {
    pub async fn open(id: &str) -> Result<Self> {
        match id {
            WINDOW_PICKER => Self::from_portal(SourceType::WINDOW).await,
            SCREEN_PICKER => Self::from_portal(SourceType::MONITOR).await,
            TEST_IMAGE if test_image_enabled() => Ok(Self {
                description: TEST_IMAGE_PIPELINE.into(),
                portal: None,
            }),
            _ => bail!("Escolha uma janela ou tela."),
        }
    }

    async fn from_portal(kind: SourceType) -> Result<Self> {
        let screencast = Screencast::new()
            .await
            .context("Este sistema não oferece captura de tela.")?;
        let session = screencast.create_session(Default::default()).await?;
        let options = SelectSourcesOptions::default()
            .set_cursor_mode(CursorMode::EMBEDDED)
            .set_sources(kind)
            .set_multiple(false)
            .set_persist_mode(PersistMode::DoNot);
        screencast.select_sources(&session, options).await?;

        let chosen = screencast
            .start(&session, None, Default::default())
            .await?
            .response()
            .context(NOTHING_CHOSEN)?;
        let node = chosen
            .streams()
            .first()
            .context(NOTHING_CHOSEN)?
            .pipe_wire_node_id();
        let pipewire = screencast
            .open_pipe_wire_remote(&session, Default::default())
            .await?;

        let description = format!(
            "pipewiresrc fd={} path={node} do-timestamp=true keepalive-time=100 ! video/x-raw",
            pipewire.as_raw_fd()
        );
        Ok(Self {
            description,
            portal: Some(Portal {
                session,
                _pipewire: pipewire,
            }),
        })
    }

    pub async fn close(self) {
        if let Some(portal) = self.portal {
            let _ = portal.session.close().await;
        }
    }
}
