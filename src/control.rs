use super::*;
use serde_json::{Value, json};
use smithay::input::keyboard::Keysym;
use smithay::reexports::calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use std::collections::{BTreeMap, HashSet};
use std::{env, fs, io, os::unix::net::UnixDatagram, path::PathBuf};

#[derive(Debug, Clone, PartialEq)]

pub struct Config {
    pub gap: i32,
    pub launcher: Vec<String>,
    pub binds: BTreeMap<Keysym, String>,
    pub minimap: bool,
    pub radius: f32,
    pub blur: f32,
    pub shadows: bool,
    pub column_width: f64,
    pub min_width: i32,
    pub opacity: f32,
    pub inactive_opacity: f32,
    pub background: [f32; 3],
    pub floating: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            gap: 25,
            launcher: vec!["fuzzel".into()],
            binds: [
                ("Space", "launcher"),
                ("Return", "terminal"),
                ("Right", "next"),
                ("Left", "prev"),
                ("o", "overview"),
                ("Home", "home"),
                ("f", "float"),
                ("t", "tile"),
                ("g", "group"),
                ("u", "ungroup"),
                ("q", "close"),
            ]
            .into_iter()
            .map(|(k, v)| (key(k).unwrap(), v.into()))
            .collect(),
            minimap: true,
            radius: 16.,
            blur: 0.,
            shadows: true,
            column_width: 0.5,
            min_width: 0,
            opacity: 1.,
            inactive_opacity: 0.9,
            background: [0.043, 0.055, 0.082],
            floating: false,
        }
    }
}
fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("fliegen")
}
fn key(name: &str) -> Result<Keysym, String> {
    match name {
        "Space" => Ok(Keysym::space),
        "Return" => Ok(Keysym::Return),
        "Right" => Ok(Keysym::Right),
        "Left" => Ok(Keysym::Left),
        "Home" => Ok(Keysym::Home),
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
            Ok(Keysym::new(k.as_bytes()[0] as u32))
        }
        _ => Err(format!("unsupported Alt key {name}")),
    }
}
fn parse(s: &str) -> Result<Config, String> {
    let doc = s
        .parse::<kdl::KdlDocument>()
        .map_err(|e| format!("{e:?}"))?;
    let mut c = Config::default();
    let mut seen = HashSet::new();
    for node in doc.nodes() {
        let name = node.name().value();
        if !seen.insert(name) || node.ty().is_some() {
            return Err(format!("duplicate or typed setting {name}"));
        }
        if name == "launcher" && node.children().is_none() {
            let args = node
                .entries()
                .iter()
                .map(|entry| {
                    if entry.ty().is_some() || entry.name().is_some() {
                        return Err("launcher takes positional strings");
                    }
                    entry
                        .value()
                        .as_string()
                        .filter(|v| !v.contains('\0'))
                        .map(str::to_owned)
                        .ok_or("launcher takes strings")
                })
                .collect::<Result<Vec<_>, _>>()?;
            if args.first().is_none_or(|a| a.trim().is_empty()) {
                return Err("missing launcher program".into());
            }
            c.launcher = args;
            continue;
        }
        if name == "binds" && node.entries().is_empty() {
            let group = node.children().ok_or("binds needs a block")?;
            c.binds.clear();
            for binding in group.nodes() {
                let k = key(binding.name().value())?;
                let [entry] = binding.entries() else {
                    return Err("expected one action per key".into());
                };
                let cmd = entry.value().as_string().ok_or("expected action name")?;
                if binding.ty().is_some()
                    || binding.children().is_some()
                    || entry.name().is_some()
                    || entry.ty().is_some()
                    || !matches!(
                        cmd,
                        "next"
                            | "prev"
                            | "float"
                            | "tile"
                            | "group"
                            | "ungroup"
                            | "home"
                            | "overview"
                            | "launcher"
                            | "terminal"
                            | "close"
                    )
                    || c.binds.insert(k, cmd.into()).is_some()
                {
                    return Err(format!("invalid or duplicate binding {binding}"));
                }
            }
            continue;
        }
        let args = node.entries();
        if args.len() != if name == "background" { 3 } else { 1 }
            || node.children().is_some()
            || args.iter().any(|e| e.name().is_some() || e.ty().is_some())
        {
            return Err(format!("invalid arguments for {name}"));
        }
        let num = |i: usize, low: f64, high: f64| {
            let x = args[i].value();
            x.as_float()
                .or_else(|| x.as_integer().map(|n| n as f64))
                .filter(|n| (low..=high).contains(n))
                .ok_or_else(|| format!("{name} expects {low}..{high}"))
        };
        let boolean = || {
            args[0]
                .value()
                .as_bool()
                .ok_or_else(|| format!("{name} expects #true or #false"))
        };
        match name {
            "gap" => {
                c.gap = args[0]
                    .value()
                    .as_integer()
                    .filter(|n| (0..=200).contains(n))
                    .ok_or("gap expects an integer in 0..200")? as i32
            }
            "minimum-column-width" => {
                c.min_width = args[0]
                    .value()
                    .as_integer()
                    .filter(|n| (0..=8192).contains(n))
                    .ok_or("minimum-column-width expects 0..8192")?
                    as i32
            }
            "column-width" => c.column_width = num(0, 0.1, 1.)?,
            "background" => {
                c.background = [
                    num(0, 0., 1.)? as f32,
                    num(1, 0., 1.)? as f32,
                    num(2, 0., 1.)? as f32,
                ]
            }
            "radius" => c.radius = num(0, 0., 100.)? as f32,
            "blur" => c.blur = num(0, 0., 12.)? as f32,
            "inactive-opacity" => c.inactive_opacity = num(0, 0.05, 1.)? as f32,
            "opacity" => c.opacity = num(0, 0.05, 1.)? as f32,
            "floating" => c.floating = boolean()?,
            "minimap" => c.minimap = boolean()?,
            "shadows" => c.shadows = boolean()?,
            _ => return Err(format!("unknown setting {name}")),
        }
    }
    Ok(c)
}
fn number(s: &str) -> Option<f64> {
    s.parse::<f64>().ok().filter(|x| x.abs() < 1e12)
}
impl App {
    fn configure(&mut self, raw: &str) -> Result<(), String> {
        let c = parse(raw)?;
        if self.config != c {
            self.config = c;
            self.arrange();
        }
        Ok(())
    }
    fn status(&self) -> Value {
        let windows: Vec<_> = self
            .views
            .iter()
            .map(|view| {
                let size = view.win.geometry().size;
                json!({
                    "id": view.id, "column": view.column,
                    "x": view.pos.x, "y": view.pos.y,
                    "width": size.w, "height": size.h
                })
            })
            .collect();
        json!({
            "workspace": self.nav.workspace, "fullscreen": self.nav.fullscreen(), "windows": windows, "outputs": self.outputs.len(),
            "x": self.cam.pos.x, "y": self.cam.pos.y, "zoom": self.cam.zoom,
            "overview": self.overview.is_some(), "gap": self.config.gap
        })
    }

    fn bookmark(&mut self, name: &str, save: bool) -> Result<(), String> {
        if name.len() > 64 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("invalid bookmark name".into());
        }
        let dir = config_dir().join("cameras");
        let path = dir.join(format!("{name}.json"));
        if save {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let data = json!([self.cam.pos.x, self.cam.pos.y, self.cam.zoom]);
            return fs::write(path, data.to_string()).map_err(|e| e.to_string());
        }
        let data = fs::read(path).map_err(|e| e.to_string())?;
        let [x, y, z]: [f64; 3] = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
        if !(0.001..=5.).contains(&z) || x.abs() > 1e15 || y.abs() > 1e15 {
            return Err("invalid camera".into());
        }
        self.stop();
        self.cam.pos = (x, y).into();
        self.cam.zoom = z;
        self.cam.target = z;
        self.overview = None;
        self.dirty = true;
        Ok(())
    }

    fn request(&mut self, input: &str) -> Result<Value, String> {
        let args: Vec<_> = input.split_whitespace().collect();
        match args.as_slice() {
            ["status"] | [] => return Ok(self.status()),
            ["pan",x,y] => {
                let delta = P::from((number(x).ok_or("invalid x")?,number(y).ok_or("invalid y")?));
                self.stop();
                self.cam.pos+=delta;
                self.dirty=true;
            }
            ["zoom",factor] => {
                let f=number(factor).filter(|v|*v>0.).ok_or("invalid factor")?;
                self.stop();
                self.cam.magnify(f,self.cursor);
            }
            ["focus",id] => {
                let i=self.views.iter().position(|v|Some(v.id)==id.parse().ok()).ok_or("unknown window")?;
                self.focus(i);
                self.center();
            }
            ["save",name] => self.bookmark(name,true)?,
            ["restore",name] => self.bookmark(name,false)?,
            ["reload"] => {
                let text=fs::read_to_string(config_dir().join("config.kdl")).map_err(|e|e.to_string())?;
                self.configure(&text)?;
            }
            ["screenshot"] => self.screenshot("screen")?,
            ["screenshot",mode]=>self.screenshot(mode)?,
            ["launcher"] => self.launch()?,
            ["quit"] => self.quit=true,
            [cmd] if self.action(cmd) => {}
            _ => return Err(concat!(
                "expected status, pan X Y, zoom FACTOR, focus ID, next, prev, tile, ",
                "float, group, ungroup, overview, home, close, save NAME, restore NAME, launcher, terminal, screenshot [screen|window|region], reload or quit"
            ).into())
        }
        Ok(json!({"ok":true}))
    }
}
pub struct Endpoint(PathBuf);
impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
pub fn install(
    handle: &LoopHandle<'_, App>,
    display: &str,
) -> Result<Endpoint, Box<dyn std::error::Error>> {
    let path = fliegen::socket_path(display);
    if path.exists() {
        let probe = UnixDatagram::unbound()?;
        if matches!(probe.connect(&path),Err(e) if e.kind()==io::ErrorKind::ConnectionRefused) {
            fs::remove_file(&path)?;
        }
    }
    let socket = UnixDatagram::bind(&path)?;
    socket.set_nonblocking(true)?;

    handle.insert_source(
        Generic::new(socket, Interest::READ, PollMode::Level),
        |_, sock, app| {
            let mut buf = [0; 4096];
            if let Ok((n, peer)) = sock.recv_from(&mut buf)
                && let Some(path) = peer.as_pathname()
            {
                let reply = app
                    .request(&String::from_utf8_lossy(&buf[..n]))
                    .unwrap_or_else(|e| json!({"error":e}));
                let _ = sock.send_to(reply.to_string().as_bytes(), path);
            }
            Ok(PostAction::Continue)
        },
    )?;
    let file = config_dir().join("config.kdl");
    let mut last = None;
    handle.insert_source(Timer::immediate(), move |_, _, app| {
        let stamp = fs::metadata(&file).and_then(|m| m.modified()).ok();
        if stamp != last {
            last = stamp;
            if let Ok(raw) = fs::read_to_string(&file)
                && let Err(e) = app.configure(&raw)
            {
                eprintln!("config: {e}");
            }
        }
        TimeoutAction::ToDuration(Duration::from_millis(500))
    })?;
    Ok(Endpoint(path))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bindings_replace_defaults() {
        let c = parse("binds { h prev; l next; }").unwrap();
        assert_eq!(c.binds.len(), 2);
        assert_eq!(c.binds[&Keysym::l], "next");
        assert!(parse("binds { h prev; h next; }").is_err());
        assert!(parse("gap 12;gap 30").is_err());
        assert!(parse("background 0.3 0.2").is_err());
    }
    #[test]
    fn launcher_args() {
        assert_eq!(
            parse(r#"launcher "rofi" "-show" "drun""#).unwrap().launcher,
            ["rofi", "-show", "drun"]
        );
        for invalid in ["launcher", "launcher 42", "launcher \"\"", "launcher bad=1"] {
            assert!(parse(invalid).is_err());
        }
    }
    #[test]
    fn validate() {
        assert!(parse("gap -1").is_err());
        assert!(parse("opacity #nan").is_err());
        assert!(parse("typo #true").is_err());
        assert_eq!(
            parse(include_str!("../config.kdl")).unwrap(),
            Config::default()
        );
        assert!(number("inf").is_none());
    }
}
