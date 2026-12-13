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
    noctalia: Option<Child>,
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
        if self
            .noctalia
            .as_mut()
            .is_some_and(|p| !matches!(p.try_wait(), Ok(None)))
        {
            self.noctalia = None;
        }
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
        if self.session.noctalia.is_some() {
            return self.session.panel("launcher").map_err(|e| e.to_string());
        }
        self.session
            .toggle(&self.config.launcher)
            .map_err(|e| format!("{}: {e}", self.config.launcher[0]))
    }
}

impl Session {
    fn shell(&self) -> Command {
        let bin = std::env::var_os("FLIEGEN_NOCTALIA").unwrap_or_else(|| "noctalia".into());
        let mut cmd = self.command(&bin);
        cmd.env("XDG_CURRENT_DESKTOP", "fliegen")
            .env("XDG_SESSION_DESKTOP", "fliegen")
            .env("DESKTOP_SESSION", "fliegen")
            .env_remove("SWAYSOCK")
            .env_remove("HYPRLAND_INSTANCE_SIGNATURE");
        cmd
    }

    pub fn panel(&mut self, panel: &str) -> std::io::Result<()> {
        if self.noctalia.is_none() {
            return Err(std::io::Error::other("Noctalia is not running"));
        }
        let mut command = self.shell();
        if panel == "settings" {
            command.args(["msg", "settings-toggle"]);
        } else {
            command.args(["msg", "panel-toggle", panel]);
        }
        self.children.push(command.spawn()?);
        Ok(())
    }

    pub fn start_noctalia(&mut self) -> std::io::Result<()> {
        use std::{env, fs, path::PathBuf};
        let runtime = PathBuf::from(
            env::var_os("XDG_RUNTIME_DIR")
                .ok_or_else(|| std::io::Error::other("missing runtime directory"))?,
        )
        .join(format!("fliegen-{}-shell", self.socket.to_string_lossy()));
        let config = runtime.join("config/noctalia");
        fs::create_dir_all(&config)?;
        let mut profile = String::from(include_str!("../examples/noctalia.toml"));
        if let Ok(path) = env::var("FLIEGEN_WALLPAPER")
            && std::path::Path::new(&path).is_file()
        {
            profile.push_str(&format!(
                "\n[wallpaper.default]\npath = {}\n",
                serde_json::Value::String(path)
            ));
        }
        fs::write(config.join("config.toml"), profile)?;
        let mut paths = vec![env::current_exe()?.parent().unwrap().to_owned()];
        paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        self.noctalia = Some(
            self.shell()
                .env(
                    "PATH",
                    env::join_paths(paths).map_err(std::io::Error::other)?,
                )
                .env("NOCTALIA_CONFIG_HOME", runtime.join("config"))
                .env("NOCTALIA_DATA_HOME", runtime.join("data"))
                .env("NOCTALIA_STATE_HOME", runtime.join("state"))
                .spawn()?,
        );
        Ok(())
    }
}
