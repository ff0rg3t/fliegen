use std::{env, fs, os::unix::net::UnixDatagram, time::Duration};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let display = env::var("WAYLAND_DISPLAY")?;
    let path = fliegen::socket_path(&format!("reply-{}", std::process::id()));
    let socket = UnixDatagram::bind(&path)?;
    let result = (|| -> std::io::Result<_> {
        socket.set_read_timeout(Some(Duration::from_secs(2)))?;
        socket.connect(fliegen::socket_path(&display))?;
        let cmd = env::args().skip(1).collect::<Vec<_>>().join(" ");
        socket.send(cmd.as_bytes())?;
        let mut buf = [0; 65536];
        let n = socket.recv(&mut buf)?;
        Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
    })();
    fs::remove_file(path)?;
    let response = result?;
    println!("{response}");
    if serde_json::from_str::<serde_json::Value>(&response)?
        .get("error")
        .is_some()
    {
        std::process::exit(1)
    }
    Ok(())
}
