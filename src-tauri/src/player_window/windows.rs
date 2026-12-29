use anyhow::Result;

pub fn open(_on_close: impl Fn() + 'static) -> Result<gst::Element> {
    let sink = gst::ElementFactory::make("d3d11videosink")
        .property_from_str("fullscreen-toggle-mode", "alt-enter")
        .build()?;
    Ok(sink)
}

pub fn close() {}
