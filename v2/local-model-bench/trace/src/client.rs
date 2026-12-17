use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
type Res<T> = Result<T, Box<dyn std::error::Error>>;
const WEIGHT: &str = "aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223";
const OPTS: &[&str] = &[
    "-a",
    "office",
    "--host",
    "127.0.0.1",
    "--jinja",
    "--seed",
    "42",
    "--temp",
    "0",
    "-c",
    "36864",
    "-ngl",
    "99",
    "--flash-attn",
    "on",
    "--cache-ram",
    "0",
    "--no-cache-prompt",
    "-ctk",
    "q4_0",
    "-ctv",
    "q4_0",
    "--no-kv-unified",
    "--no-ui",
    "--reasoning",
    "off",
    "-b",
    "512",
    "-ub",
    "256",
    "--no-context-shift",
];
fn digest(path: &str) -> Res<String> {
    let mut h = Sha256::new();
    io::copy(&mut File::open(path)?, &mut h)?;
    Ok(format!("{:x}", h.finalize()))
}
struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
struct Client {
    http: ureq::Agent,
    url: String,
    key: String,
}

fn start(engine: &str, model: &str, ctx: usize, log: &Path) -> Res<(Server, Client)> {
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    use std::hash::BuildHasher;
    let rand = std::collections::hash_map::RandomState::new();
    let key = format!("{:016x}{:016x}", rand.hash_one(0u8), rand.hash_one(1u8));
    let mut cmd = Command::new(engine);
    cmd.args(["-m", model]);
    for x in OPTS {
        if *x == "36864" {
            cmd.arg(ctx.to_string());
        } else {
            cmd.arg(x);
        }
    }
    cmd.args([
        "--parallel",
        "1",
        "--port",
        &port.to_string(),
        "--api-key",
        &key,
    ]);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(log)?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = Server(cmd.spawn()?);
    let http = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(240)))
        .build()
        .new_agent();
    let url = format!("http://127.0.0.1:{port}");
    for _ in 0..300 {
        if child.0.try_wait()?.is_some() {
            return Err(format!("engine failed, see {}", log.display()).into());
        }
        if http
            .get(format!("{url}/health"))
            .header("x-api-key", &key)
            .call()
            .is_ok()
        {
            return Ok((child, Client { http, url, key }));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err("startup timeout".into())
}
