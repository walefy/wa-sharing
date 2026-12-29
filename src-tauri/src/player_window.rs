//! Janela nativa do vídeo.
use anyhow::Result;

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use anyhow::anyhow;
    use gst::{glib::translate::ToGlibPtr, prelude::*};
    use gtk::{glib::translate::FromGlibPtrNone, prelude::*};
    use std::cell::RefCell;

    thread_local!(static WINDOW: RefCell<Option<gtk::Window>> = const { RefCell::new(None) });

    /// Chamar na thread principal. F11 ou dois cliques alternam a tela cheia; Esc sai dela.
    pub fn open(on_close: impl Fn() + 'static) -> Result<gst::Element> {
        // No Wayland, o gtkglsink quebra o OpenGL da interface ao fechar (eglMakeCurrent failed) e não abre de novo.
        let wayland = gtk::gdk::Display::default().is_some_and(|d| d.type_().name().contains("Wayland"));
        let (video, sink) = if wayland {
            let video = gst::ElementFactory::make("gtkwaylandsink").build()?;
            (video.clone(), video)
        } else {
            let video = gst::ElementFactory::make("gtkglsink").build()?;
            (video.clone(), gst::ElementFactory::make("glsinkbin").property("sink", &video).build()?)
        };
        let object: gst::glib::Object = gst::prelude::ObjectExt::property(&video, "widget");
        let raw: *mut gst::glib::gobject_ffi::GObject = object.to_glib_none().0;
        // SAFETY: o gtkglsink entrega um GtkWidget; o GTK aqui e o do plugin são a mesma biblioteca.
        let widget = unsafe { gtk::Widget::from_glib_none(raw.cast::<gtk::ffi::GtkWidget>()) };
        if !widget.is::<gtk::DrawingArea>() && !widget.is::<gtk::GLArea>() { return Err(anyhow!("saída de vídeo inesperada")); }

        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("WA Sharing, assistindo");
        window.set_default_size(1280, 720);
        window.add_events(gtk::gdk::EventMask::BUTTON_PRESS_MASK);
        window.add(&widget);
        let toggle = |w: &gtk::Window| {
            let full = w.window().is_some_and(|g| g.state().contains(gtk::gdk::WindowState::FULLSCREEN));
            if full { w.unfullscreen() } else { w.fullscreen() }
        };
        window.connect_key_press_event(move |w, e| {
            match e.keyval() { gtk::gdk::keys::constants::F11 => toggle(w), gtk::gdk::keys::constants::Escape => w.unfullscreen(), _ => {} }
            gtk::glib::Propagation::Proceed
        });
        window.connect_button_press_event(move |w, e| {
            if e.event_type() == gtk::gdk::EventType::DoubleButtonPress { toggle(w); }
            gtk::glib::Propagation::Proceed
        });
        // Só esconde: o vídeo precisa parar antes de a janela dele ser destruída. Quem fecha é close().
        window.connect_delete_event(move |w, _| { w.hide(); on_close(); gtk::glib::Propagation::Stop });
        window.show();
        // O vídeo só aparece quando o formato chega; antes disso o tamanho dele é zero.
        let pad = sink.static_pad("sink").ok_or_else(|| anyhow!("saída de vídeo sem entrada"))?;
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, |_, info| {
            if info.event().is_some_and(|e| e.type_() == gst::EventType::Caps) {
                gtk::glib::idle_add_once(|| WINDOW.with(|w| if let Some(w) = &*w.borrow() && w.is_visible() { w.show_all() }));
                return gst::PadProbeReturn::Remove;
            }
            gst::PadProbeReturn::Ok
        });
        WINDOW.with(|w| *w.borrow_mut() = Some(window));
        Ok(sink)
    }
    /// Chamar na thread principal.
    pub fn close() {
        let window = WINDOW.with(|w| w.borrow_mut().take());
        if let Some(window) = window { unsafe { window.destroy(); } }
    }
}

#[cfg(windows)]
pub use win::*;
#[cfg(windows)]
mod win {
    use super::*;
    /// O d3d11videosink cria a própria janela; Alt+Enter alterna a tela cheia. Fechá-la gera um erro na pipeline.
    pub fn open(_on_close: impl Fn() + 'static) -> Result<gst::Element> {
        Ok(gst::ElementFactory::make("d3d11videosink").property_from_str("fullscreen-toggle-mode", "alt-enter").build()?)
    }
    pub fn close() {}
}
