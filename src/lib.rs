use std::{env, path::PathBuf};
pub fn socket_path(display: &str) -> PathBuf {
    PathBuf::from(env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR required"))
        .join(format!("fliegen-{}.sock", display.replace('/', "_")))
}
