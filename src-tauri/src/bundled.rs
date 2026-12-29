use std::env;

pub fn use_bundled_plugins() {
    let Ok(program) = env::current_exe() else {
        return;
    };
    let plugins = program.with_file_name("gstreamer-plugins");
    if plugins.is_dir() {
        unsafe { env::set_var("GST_PLUGIN_SYSTEM_PATH_1_0", plugins) };
    }
}
