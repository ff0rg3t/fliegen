use super::*;
use std::{
    ffi::OsString,
    process::{Child, Command},
};

#[derive(Default)]
pub struct Session {
    pub socket: OsString,
    pub xdisplay: Option<String>,
    launcher: Option<Child>,
    children: Vec<Child>,
}

impl Session {
    fn command(&self, program: &std::ffi::OsStr) -> Command {
        let mut cmd = Command::new(program);
        cmd.env("WAYLAND_DISPLAY", &self.socket)
            .env_remove("WAYLAND_SOCKET")
            .env_remove("NIRI_SOCKET")
            .env_remove("XDG_ACTIVATION_TOKEN")
            .env_remove("DISPLAY")
            .envs(self.xdisplay.as_ref().map(|x| ("DISPLAY", x)));
        cmd
    }

    pub fn spawn(
        &mut self,
        program: OsString,
        args: impl IntoIterator<Item = OsString>,
    ) -> std::io::Result<()> {
        self.children
            .push(self.command(&program).args(args).spawn()?);
        Ok(())
    }

    pub fn reap(&mut self) {
        self.children
            .retain_mut(|p| matches!(p.try_wait(), Ok(None)));
        if self
            .launcher
            .as_mut()
            .is_some_and(|p| !matches!(p.try_wait(), Ok(None)))
        {
            self.launcher = None;
        }
    }

    fn toggle(&mut self, argv: &[String]) -> std::io::Result<()> {
        self.reap();
        if let Some(mut old) = self.launcher.take() {
            let _ = old.kill();
            self.children.push(old);
            return Ok(());
        }
        let mut cmd = self.command(argv[0].as_ref());
        cmd.args(&argv[1..]);
        if argv == ["fuzzel"]
            && let Some(path) = std::env::var_os("FLIEGEN_FUZZEL_CONFIG")
        {
            cmd.arg("--config").arg(path);
        }
        self.launcher = Some(cmd.spawn()?);
        Ok(())
    }
}

impl App {
    pub fn launch(&mut self) -> Result<(), String> {
        self.session
            .toggle(&self.config.launcher)
            .map_err(|e| format!("{}: {e}", self.config.launcher[0]))
    }
}
