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
    shell_command: Option<Command>,
    retry_at: Option<Instant>,
    failures: u32,
    started: Option<Instant>,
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
        if let Some(child) = self.noctalia.as_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            eprintln!("Noctalia exited ({status})");
            self.noctalia = None;
            if self
                .started
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(30))
            {
                self.failures = 0;
            }
            self.schedule_restart();
        }
        if self.retry_at.is_some_and(|t| Instant::now() >= t) {
            self.launch_shell();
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
        let bin = shell_program();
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

    pub fn has_shell(&self) -> bool {
        self.noctalia.is_some()
    }
    pub fn message(&mut self, message: &str) -> std::io::Result<()> {
        self.children.push(
            self.shell()
                .arg("msg")
                .args(message.split_ascii_whitespace())
                .spawn()?,
        );
        Ok(())
    }
    pub fn start_noctalia(&mut self, direct: bool) -> std::io::Result<()> {
        use std::{env, fs, path::PathBuf};
        let runtime = PathBuf::from(
            env::var_os("XDG_RUNTIME_DIR")
                .ok_or_else(|| std::io::Error::other("missing runtime directory"))?,
        )
        .join(format!("fliegen-{}-shell", self.socket.to_string_lossy()));
        let directory = |var: &str, fallback: &str, nested: &str| {
            if direct {
                env::var_os(var)
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(fallback)
                    })
                    .join("fliegen")
            } else {
                runtime.join(nested)
            }
        };
        let config = directory("XDG_CONFIG_HOME", ".config", "config");
        let state = directory("XDG_STATE_HOME", ".local/state", "state");
        let data = directory("XDG_DATA_HOME", ".local/share", "data");
        fs::create_dir_all(config.join("noctalia"))?;
        let mut profile = String::from(include_str!("../examples/noctalia.toml"));
        if direct {
            profile = profile.replace("enable_daemon = false", "enable_daemon = true");
        }
        if let Some(path) = env::var_os("FLIEGEN_IRIS")
            && let Ok(text) = fs::read_to_string(path)
            && let Ok(iris) = serde_json::from_str::<serde_json::Value>(&text)
        {
            apply_iris(&mut profile, &iris);
        }
        if let Ok(path) = env::var("FLIEGEN_WALLPAPER")
            && std::path::Path::new(&path).is_file()
        {
            profile.push_str(&format!(
                "\n[wallpaper.default]\npath = {}\n",
                serde_json::Value::String(path)
            ));
        }
        let path = config.join("noctalia/config.toml");
        if !direct || !path.try_exists()? {
            fs::write(path, profile)?;
        }
        let mut paths = vec![env::current_exe()?.parent().unwrap().to_owned()];
        paths.extend(env::split_paths(&env::var_os("PATH").unwrap_or_default()));
        let mut command = self.shell();
        command
            .env(
                "PATH",
                env::join_paths(paths).map_err(std::io::Error::other)?,
            )
            .env("NOCTALIA_CONFIG_HOME", config)
            .env("NOCTALIA_DATA_HOME", data)
            .env("NOCTALIA_STATE_HOME", state);
        self.shell_command = Some(command);
        self.launch_shell();
        Ok(())
    }

    fn schedule_restart(&mut self) {
        let delay = Duration::from_secs((1u64 << self.failures.min(5)).min(30));
        self.failures = self.failures.saturating_add(1);
        self.retry_at = Some(Instant::now() + delay);
    }

    fn launch_shell(&mut self) {
        let Some(command) = &mut self.shell_command else {
            return;
        };
        match command.spawn() {
            Ok(child) => {
                self.started = Some(Instant::now());
                self.noctalia = Some(child);
                self.retry_at = None;
            }
            Err(err) => {
                eprintln!("Could not start Noctalia: {err}");
                self.schedule_restart();
            }
        }
    }
}

// Resolve against the session PATH before start_noctalia adds fliegen's directory.
// Otherwise an installed /usr/bin/fliegen can bypass a working user wrapper.
fn shell_program() -> OsString {
    let program = std::env::var_os("FLIEGEN_NOCTALIA").unwrap_or_else(|| "noctalia".into());
    resolve_program(&program, &std::env::var_os("PATH").unwrap_or_default())
}

fn resolve_program(program: &std::ffi::OsStr, path: &std::ffi::OsStr) -> OsString {
    use std::os::unix::fs::PermissionsExt;
    if std::path::Path::new(program).components().count() > 1 {
        return program.to_owned();
    }
    for directory in std::env::split_paths(path) {
        let candidate = directory.join(program);
        if candidate
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            && let Ok(absolute) = std::path::absolute(candidate)
        {
            return absolute.into_os_string();
        }
    }
    program.to_owned()
}

// Import only visual preferences. Never evaluate launch commands from another desktop.
fn apply_iris(profile: &mut String, iris: &serde_json::Value) {
    let mut section = "";
    let mut output = String::new();
    for line in profile.lines() {
        if line.starts_with('[') {
            section = line;
        }
        let key = line
            .split_once(" = ")
            .map(|(key, _)| key)
            .unwrap_or_default();
        let value = match (section, key) {
            ("[shell]", "font_family") => iris
                .pointer("/appearance/typography/mainFont")
                .and_then(|v| v.as_str())
                .filter(|v| !v.is_empty())
                .map(|v| serde_json::json!(v)),
            ("[dock]", "pinned") => {
                iris.pointer("/apps/pinned")
                    .and_then(|v| v.as_array())
                    .map(|ids| {
                        serde_json::json!(
                            ids.iter()
                                .filter_map(|v| v.as_str())
                                .filter(|s| !s.is_empty()
                                    && s.bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
                                .take(32)
                                .collect::<Vec<_>>()
                        )
                    })
            }
            ("[dock]", "icon_size") => iris
                .pointer("/iris/dock/iconSize")
                .and_then(|v| v.as_u64())
                .map(|n| n.clamp(16, 80).into()),
            ("[bar.main]", "thickness") => iris
                .pointer("/iris/bar/height")
                .and_then(|v| v.as_u64())
                .map(|n| n.clamp(24, 72).into()),
            ("[bar.main]", "margin_ends" | "margin_edge") => iris
                .pointer("/iris/bar/margin")
                .and_then(|v| v.as_u64())
                .map(|n| n.min(40).into()),
            _ => None,
        };
        if let Some(value) = value {
            output.push_str(&format!("{key} = {value}"));
        } else {
            output.push_str(line);
        }
        output.push('\n');
    }
    *profile = output;
}
#[cfg(test)]
mod tests {
    #[test]
    fn preserves_selected_shell_program() {
        use std::ffi::OsStr;
        let shell = super::resolve_program(OsStr::new("sh"), OsStr::new("/bin:/usr/bin"));
        assert_eq!(shell, OsStr::new("/bin/sh"));
        assert_eq!(
            super::resolve_program(OsStr::new("/custom/noctalia"), OsStr::new("/usr/bin")),
            OsStr::new("/custom/noctalia")
        );
        assert_eq!(
            super::resolve_program(OsStr::new("noctalia"), OsStr::new("/nonexistent")),
            OsStr::new("noctalia")
        );
    }

    #[test]
    fn imports_visual_settings_without_commands() {
        let mut profile = include_str!("../examples/noctalia.toml").to_string();
        super::apply_iris(
            &mut profile,
            &serde_json::json!({"apps":{"pinned":["kitty","bad command","org.gnome.Nautilus"]},"iris":{"bar":{"height":42,"margin":10}}}),
        );
        assert!(profile.contains("thickness = 42"));
        assert!(profile.contains("margin_ends = 10"));
        assert!(profile.contains(r#"pinned = ["kitty","org.gnome.Nautilus"]"#));
        assert!(!profile.contains("bad command"));
    }
}
