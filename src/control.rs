use super::*;
use serde::Deserialize;
use serde_json::{Value, json};
use smithay::reexports::calloop::{
    LoopHandle,
    timer::{TimeoutAction, Timer},
};
use std::{env, fs, io, os::unix::net::UnixDatagram, path::PathBuf};

#[derive(Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub gap: i32,
    pub minimap: bool,
    pub radius: f32,
    pub blur: f32,
    pub shadows: bool,
    pub column_width: f64,
    pub opacity: f32,
    pub background: [f32; 3],
    pub floating: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            gap: 14,
            minimap: true,
            radius: 12.,
            blur: 0.,
            shadows: true,
            column_width: 0.6,
            opacity: 1.,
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
fn parse(s: &str) -> Result<Config, String> {
    let c: Config = toml::from_str(s).map_err(|e| e.to_string())?;
    if !(0.0..=100.).contains(&c.radius)
        || !(0.0..=12.).contains(&c.blur)
        || !(0..=200).contains(&c.gap)
        || !(0.1..=1.).contains(&c.column_width)
        || !(0.05..=1.).contains(&c.opacity)
        || c.background.iter().any(|v| !(0.0..=1.).contains(v))
    {
        return Err("invalid size or color".into());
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
    fn request(&mut self, input: &str) -> Result<Value, String> {
        let args: Vec<_> = input.split_whitespace().collect();
        match args.as_slice(){
 ["status"]|[]=>return Ok(json!({"x":self.cam.pos.x,"y":self.cam.pos.y,"zoom":self.cam.zoom,"overview":self.overview.is_some(),"outputs":self.outputs.len(),"gap":self.config.gap,"windows":self.views.iter().map(|v|json!({"id":v.id,"x":v.pos.x,"y":v.pos.y,"column":v.column,"width":v.win.geometry().size.w,"height":v.win.geometry().size.h})).collect::<Vec<_>>()})),
 ["pan",x,y]=>{let delta=P::from((number(x).ok_or("invalid x")?,number(y).ok_or("invalid y")?));self.stop();self.cam.pos+=delta;}
 ["zoom",factor]=>{let f=number(factor).filter(|v|*v>0.).ok_or("invalid factor")?;self.stop();self.cam.magnify(f,self.cursor);}
 ["focus",id]=>{let i=self.views.iter().position(|v|Some(v.id)==id.parse().ok()).ok_or("unknown window")?;self.focus(i);self.center();}
 ["save"|"restore",name] if name.len()<=64 && name.chars().all(|c|c.is_ascii_alphanumeric()||c=='-')=>{
 let dir=config_dir().join("cameras");let path=dir.join(format!("{name}.json"));
 if args[0]=="save"{fs::create_dir_all(dir).map_err(|e|e.to_string())?;fs::write(path,json!([self.cam.pos.x,self.cam.pos.y,self.cam.zoom]).to_string()).map_err(|e|e.to_string())?;}
 else{let [x,y,z]:[f64;3]=serde_json::from_slice(&fs::read(path).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
 if !(0.001..=5.).contains(&z)||x.abs()>1e15||y.abs()>1e15{return Err("invalid camera".into())}
 self.stop();self.cam.pos=(x,y).into();self.cam.zoom=z;self.cam.target=z;self.overview=None;}
 }
 ["reload"]=>self.configure(&fs::read_to_string(config_dir().join("config.toml")).map_err(|e|e.to_string())?)?,
 ["quit"]=>self.quit=true,
 [cmd] if self.action(cmd)=>{},
 _=>return Err("expected status, pan X Y, zoom FACTOR, focus ID, next, prev, tile, float, group, ungroup, overview, home, close, save NAME, restore NAME, reload or quit".into())
 }
        self.dirty = true;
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
    let file = config_dir().join("config.toml");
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
    fn validate() {
        assert!(parse("gap=-1").is_err());
        assert!(parse("opacity=nan").is_err());
        assert!(parse("typo=true").is_err());
        assert_eq!(
            parse(include_str!("../config.toml")).unwrap(),
            Config::default()
        );
        assert!(number("inf").is_none());
    }
}
