use anyhow::{Context, Result, bail};
use gst::{glib::translate::ToGlibPtr, prelude::*};
use gtk::{
    gdk::{self, EventMask, EventType, WindowState, keys::constants as keys},
    glib::{self, Propagation, translate::FromGlibPtrNone},
    prelude::*,
};
use std::cell::RefCell;

thread_local!(static WINDOW: RefCell<Option<gtk::Window>> = const { RefCell::new(None) });

pub fn open(on_close: impl Fn() + 'static) -> Result<gst::Element> {
    let (sink, widget) = video_output()?;
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_title("WA Sharing, assistindo");
    window.set_default_size(1280, 720);
    window.add(&widget);
    enable_fullscreen_shortcuts(&window);
    window.connect_delete_event(move |window, _| {
        window.hide();
        on_close();
        Propagation::Stop
    });
    window.show();
    show_video_after_first_format(&sink)?;
    WINDOW.with(|current| current.replace(Some(window)));
    Ok(sink)
}

pub fn close() {
    let window = WINDOW.with(|current| current.take());
    if let Some(window) = window {
        unsafe { window.destroy() };
    }
}

fn video_output() -> Result<(gst::Element, gtk::Widget)> {
    if is_wayland() {
        let video = gst::ElementFactory::make("gtkwaylandsink").build()?;
        let widget = video_widget(&video)?;
        return Ok((video, widget));
    }
    let video = gst::ElementFactory::make("gtkglsink").build()?;
    let widget = video_widget(&video)?;
    let sink = gst::ElementFactory::make("glsinkbin")
        .property("sink", &video)
        .build()?;
    Ok((sink, widget))
}

fn is_wayland() -> bool {
    gdk::Display::default().is_some_and(|display| display.type_().name().contains("Wayland"))
}

fn video_widget(video: &gst::Element) -> Result<gtk::Widget> {
    let object: gst::glib::Object = gst::prelude::ObjectExt::property(video, "widget");
    let pointer: *mut gst::glib::gobject_ffi::GObject = object.to_glib_none().0;
    let widget = unsafe { gtk::Widget::from_glib_none(pointer.cast::<gtk::ffi::GtkWidget>()) };
    if !widget.is::<gtk::DrawingArea>() && !widget.is::<gtk::GLArea>() {
        bail!("saída de vídeo inesperada");
    }
    Ok(widget)
}

fn enable_fullscreen_shortcuts(window: &gtk::Window) {
    window.add_events(EventMask::BUTTON_PRESS_MASK);
    window.connect_key_press_event(|window, event| {
        match event.keyval() {
            keys::F11 => toggle_fullscreen(window),
            keys::Escape => window.unfullscreen(),
            _ => {}
        }
        Propagation::Proceed
    });
    window.connect_button_press_event(|window, event| {
        if event.event_type() == EventType::DoubleButtonPress {
            toggle_fullscreen(window);
        }
        Propagation::Proceed
    });
}

fn toggle_fullscreen(window: &gtk::Window) {
    let is_fullscreen = window
        .window()
        .is_some_and(|surface| surface.state().contains(WindowState::FULLSCREEN));
    if is_fullscreen {
        window.unfullscreen();
    } else {
        window.fullscreen();
    }
}

fn show_video_after_first_format(sink: &gst::Element) -> Result<()> {
    let input = sink
        .static_pad("sink")
        .context("saída de vídeo sem entrada")?;
    input.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, |_, info| {
        let has_format = info
            .event()
            .is_some_and(|event| event.type_() == gst::EventType::Caps);
        if !has_format {
            return gst::PadProbeReturn::Ok;
        }
        glib::idle_add_once(show_video);
        gst::PadProbeReturn::Remove
    });
    Ok(())
}

fn show_video() {
    WINDOW.with_borrow(|current| {
        if let Some(window) = current
            && window.is_visible()
        {
            window.show_all();
        }
    });
}
