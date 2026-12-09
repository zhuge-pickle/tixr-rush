use crate::{
    clock,
    config::{self, Config},
};
use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    net::TcpStream,
    path::PathBuf,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, stream::MaybeTlsStream};

#[derive(Debug, Deserialize)]
struct Target {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    websocket: Option<String>,
}
fn targets(port: u16) -> Result<Vec<Target>> {
    Ok(clock::agent(3)
        .get(format!("http://127.0.0.1:{port}/json/list"))
        .call()?
        .body_mut()
        .read_json()?)
}
pub fn chrome_path(cfg: &Config) -> Result<PathBuf> {
    if let Some(path) = &cfg.chrome_path {
        let path = config::expand(path);
        if path.is_file() {
            return Ok(path);
        }
        bail!("설정한 Chrome 실행 파일이 없습니다: {}", path.display());
    }
    let mut paths = vec![
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        config::home().join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        config::home().join(".local/opt/tixr-rush-chrome/opt/google/chrome/chrome"),
    ];
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
        ] {
            paths.push(dir.join(name));
        }
    }
    paths.into_iter().find(|p| p.is_file()).context("Chrome이 없습니다. macOS: brew install --cask google-chrome / Linux: Chrome 설치 후 chrome_path 지정")
}
pub fn ensure(cfg: &Config, url: &str) -> Result<()> {
    if targets(cfg.chrome_debug_port).is_ok() {
        return Ok(());
    }
    let profile = config::expand(&cfg.profile_dir);
    config::private_dir(&profile)?;
    Command::new(chrome_path(cfg)?)
        .arg(format!("--remote-debugging-port={}", cfg.chrome_debug_port))
        .arg("--remote-debugging-address=127.0.0.1")
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(["--no-first-run", "--no-default-browser-check"])
        .args(&cfg.chrome_extra_args)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..60 {
        if targets(cfg.chrome_debug_port).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(250));
    }
    bail!("Chrome 연결 실패. 같은 전용 프로필의 Chrome을 닫은 뒤 다시 시도하세요.")
}
pub fn open_control(cfg: &Config, url: &str) -> Result<u16> {
    // A separate Chrome process keeps the recovery button available when the ticket browser exits.
    let profile = config::expand(&cfg.profile_dir).join("rush-dashboard");
    config::private_dir(&profile)?;
    Command::new(chrome_path(cfg)?)
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--remote-debugging-port=0",
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--window-size=600,900",
        ])
        .args(&cfg.chrome_extra_args)
        .arg(format!("--app={url}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let active_port = profile.join("DevToolsActivePort");
    for _ in 0..60 {
        let port = std::fs::read_to_string(&active_port)
            .ok()
            .and_then(|v| v.lines().next()?.parse::<u16>().ok());
        if let Some(port) = port.filter(|p| targets(*p).is_ok()) {
            return Ok(port);
        }
        thread::sleep(Duration::from_millis(100));
    }
    bail!("대시보드 Chrome을 열 수 없습니다.")
}
fn is_tixr(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .is_some_and(|h| h == "tixr.com" || h.ends_with(".tixr.com"))
}
fn matches_event_page(event: &url::Url, candidate: &str) -> bool {
    let Ok(tab) = url::Url::parse(candidate) else {
        return false;
    };
    if tab.origin() != event.origin() || tab.path() != event.path() {
        return false;
    }
    let collection = event.query_pairs().find(|(key, _)| key == "COL");
    collection.is_none_or(|pair| tab.query_pairs().any(|candidate| candidate == pair))
}

pub fn control_is_open(port: u16, host: &str) -> bool {
    let url = format!("http://{host}/");
    targets(port).is_ok_and(|pages| {
        pages
            .iter()
            .any(|p| p.kind == "page" && p.url.split('#').next() == Some(url.as_str()))
    })
}

pub fn window_state(port: u16, id: &str, event: &str, checkout: bool) -> &'static str {
    let Ok(pages) = targets(port) else {
        return "unreachable";
    };
    let Some(page) = pages.iter().find(|p| p.id == id) else {
        return "closed";
    };
    if let (Ok(event), Ok(tab)) = (url::Url::parse(event), url::Url::parse(&page.url)) {
        let same_event = event.origin() == tab.origin() && event.path() == tab.path();
        let checkout_route = is_tixr(&page.url)
            && (tab.host_str() == Some("checkout.tixr.com")
                || tab.path_segments().into_iter().flatten().any(|part| {
                    matches!(
                        part,
                        "checkout" | "cart" | "orders" | "order" | "payment" | "purchase"
                    )
                }));
        if matches_event_page(&event, &page.url) || (checkout && (same_event || checkout_route)) {
            return "open";
        }
    }
    "elsewhere"
}

const PROFILE_PAGE: &str = "https://www.tixr.com/home/profile";

pub fn open_account(port: u16) -> Result<()> {
    Browser::chrome(port)?.call("Target.createTarget", json!({"url":PROFILE_PAGE}))?;
    Ok(())
}

pub fn account_state(port: u16) -> Result<String> {
    let mut chrome = Browser::chrome(port)?;
    let target = chrome.call(
        "Target.createTarget",
        json!({"url":PROFILE_PAGE, "background":true}),
    )?;
    let id = target["targetId"].as_str().context("계정 확인 탭 없음")?;
    let result = (|| -> Result<String> {
        let mut page = Browser::attach_page(port, id)?;
        let deadline = Instant::now() + Duration::from_secs(32);
        let mut last = String::new();
        while Instant::now() < deadline {
            let value = page
                .eval(include_str!("../assets/account.js"))
                .unwrap_or_default();
            if let Some(s) = value.as_str().filter(|s| *s != "loading") {
                if s == last {
                    return Ok(s.to_string());
                }
                last = s.into();
            } else {
                last.clear();
            }
            thread::sleep(Duration::from_millis(500));
        }
        Ok("unknown".into())
    })();
    let _ = chrome.call("Target.closeTarget", json!({"targetId":id}));
    result
}

pub struct Browser {
    socket: WebSocket<MaybeTlsStream<TcpStream>>,
    seq: u64,
    port: u16,
    pub(crate) id: String,
    known: HashSet<String>,
    event_url: Option<url::Url>,
}
impl Browser {
    pub fn connect(cfg: &Config) -> Result<Self> {
        ensure(cfg, &cfg.event_url)?;
        let pages = targets(cfg.chrome_debug_port)?;
        let event_url = url::Url::parse(&cfg.event_url)?;
        let existing = pages
            .iter()
            .find(|page| page.kind == "page" && matches_event_page(&event_url, &page.url));
        let mut browser = if let Some(target) = existing {
            Self::from_target(
                target,
                cfg.chrome_debug_port,
                pages.iter().map(|p| p.id.clone()).collect(),
            )?
        } else {
            // Opening a new event must leave the other event's tab and cart intact.
            let mut endpoint = url::Url::parse(&format!(
                "http://127.0.0.1:{}/json/new",
                cfg.chrome_debug_port
            ))?;
            endpoint.set_query(Some("about:blank"));
            let target: Target = clock::agent(5)
                .put(endpoint.as_str())
                .send_empty()?
                .body_mut()
                .read_json()?;
            let mut browser = Self::from_target(
                &target,
                cfg.chrome_debug_port,
                pages
                    .iter()
                    .map(|p| p.id.clone())
                    .chain(std::iter::once(target.id.clone()))
                    .collect(),
            )?;
            browser.navigate(&cfg.event_url)?;
            browser
        };
        browser.event_url = Some(event_url);
        Ok(browser)
    }
    fn from_target(target: &Target, port: u16, known: HashSet<String>) -> Result<Self> {
        let url = target
            .websocket
            .as_ref()
            .context("Chrome WebSocket 주소 없음")?;
        let mut browser = Self::socket(url, port, target.id.clone(), known)?;
        browser.call("Page.enable", json!({}))?;
        browser.call("Runtime.enable", json!({}))?;
        Ok(browser)
    }
    fn socket(url: &str, port: u16, id: String, known: HashSet<String>) -> Result<Self> {
        let (mut socket, _) = tungstenite::connect(url)?;
        if let MaybeTlsStream::Plain(stream) = socket.get_mut() {
            stream.set_read_timeout(Some(Duration::from_secs(5)))?;
            stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        }
        Ok(Self {
            socket,
            seq: 0,
            port,
            id,
            known,
            event_url: None,
        })
    }
    fn chrome(port: u16) -> Result<Self> {
        let info: Value = clock::agent(2)
            .get(format!("http://127.0.0.1:{port}/json/version"))
            .call()?
            .body_mut()
            .read_json()?;
        Self::socket(
            info["webSocketDebuggerUrl"]
                .as_str()
                .context("Chrome 연결 주소 없음")?,
            port,
            String::new(),
            HashSet::new(),
        )
    }
    fn attach_page(port: u16, id: &str) -> Result<Self> {
        for _ in 0..20 {
            let pages = targets(port)?;
            if let Some(page) = pages.iter().find(|p| p.id == id && p.websocket.is_some()) {
                return Self::from_target(page, port, pages.iter().map(|p| p.id.clone()).collect());
            }
            thread::sleep(Duration::from_millis(100));
        }
        bail!("새 Chrome 창에 연결하지 못했습니다.")
    }
    pub fn new_event_window(cfg: &Config) -> Result<Self> {
        ensure(cfg, "about:blank")?;
        let mut chrome = Self::chrome(cfg.chrome_debug_port)?;
        let target = chrome.call(
            "Target.createTarget",
            json!({"url":"about:blank", "newWindow":true}),
        )?;
        let id = target["targetId"].as_str().context("새 창 ID 없음")?;
        let mut page = Self::attach_page(cfg.chrome_debug_port, id)?;
        page.navigate(&cfg.event_url)?;
        page.event_url = Some(url::Url::parse(&cfg.event_url)?);
        Ok(page)
    }
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.seq += 1;
        let id = self.seq;
        self.socket.send(Message::Text(
            json!({"id":id,"method":method,"params":params})
                .to_string()
                .into(),
        ))?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(8) {
            let message = self.socket.read()?;
            if let Message::Text(text) = message {
                let response: Value = serde_json::from_str(&text)?;
                if response["id"].as_u64() != Some(id) {
                    continue;
                }
                if let Some(error) = response.get("error") {
                    bail!("Chrome {method}: {error}");
                }
                return Ok(response["result"].clone());
            }
        }
        bail!("Chrome 응답 시간 초과: {method}")
    }
    pub fn eval(&mut self, expression: &str) -> Result<Value> {
        let result = self.call(
            "Runtime.evaluate",
            json!({"expression":expression,"returnByValue":true,"awaitPromise":true}),
        )?;
        if result.get("exceptionDetails").is_some() {
            bail!("페이지의 DOM 처리 실패");
        }
        Ok(result["result"]["value"].clone())
    }
    pub fn invoke(&mut self, method: &str, args: Value) -> Result<Value> {
        let expression = format!(
            "({})[{}]({})",
            include_str!("../assets/dom.js"),
            serde_json::to_string(method)?,
            args
        );
        if let Some(event) = self
            .event_url
            .as_ref()
            .filter(|_| matches!(method, "action" | "finalClick"))
        {
            let path = serde_json::to_string(event.path())?;
            return self.eval(&format!("(()=>{{if(location.protocol!=='https:' || !/(^|[.])tixr[.]com$/.test(location.hostname) || (location.pathname.includes('/events/') && location.pathname!=={path}))throw Error('Wrong event tab');return {expression};}})()"));
        }
        self.eval(&expression)
    }
    pub fn navigate(&mut self, url: &str) -> Result<()> {
        let result = self.call("Page.navigate", json!({"url":url}))?;
        if let Some(error) = result.get("errorText") {
            bail!("페이지 이동 실패: {error}");
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(200));
            if self
                .eval("document.readyState")
                .ok()
                .is_some_and(|v| v == "interactive" || v == "complete")
            {
                return Ok(());
            }
        }
        bail!("페이지 로드 시간 초과")
    }
    pub fn reload(&mut self) -> Result<()> {
        self.call("Page.reload", json!({}))?;
        Ok(())
    }
    pub fn front(&mut self) -> Result<()> {
        self.call("Page.bringToFront", json!({}))?;
        Ok(())
    }
    pub fn follow_new_tab(&mut self) -> Result<()> {
        let pages = targets(self.port)?;
        let candidates: Vec<_> = pages
            .iter()
            .filter(|p| p.kind == "page" && !self.known.contains(&p.id) && is_tixr(&p.url))
            .collect();
        if !candidates.is_empty() {
            let info = self.call("Target.getTargets", json!({}))?;
            let fresh = candidates.into_iter().find(|page| {
                info["targetInfos"].as_array().is_some_and(|targets| {
                    targets
                        .iter()
                        .any(|t| t["targetId"] == page.id && t["openerId"] == self.id)
                })
            });
            if let Some(target) = fresh {
                let mut next = Self::from_target(target, self.port, self.known.clone())?;
                next.event_url = self.event_url.clone();
                *self = next;
            }
        }
        self.known.extend(
            pages
                .iter()
                .filter(|page| !page.url.is_empty() && page.url != "about:blank")
                .map(|page| page.id.clone()),
        );
        if !pages.iter().any(|p| p.id == self.id) {
            bail!("예매 창이 닫혔습니다. 예매 새 창 열기를 누르세요.");
        }
        Ok(())
    }
    pub fn screenshot(&mut self, name: &str) -> Result<PathBuf> {
        let dir = config::log_dir();
        config::private_dir(&dir)?;
        let response = self.call("Page.captureScreenshot", json!({"format":"png"}))?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(response["data"].as_str().context("스크린샷 없음")?)?;
        let path = dir.join(format!(
            "{}_{}.png",
            chrono::Local::now().format("%Y%m%d_%H%M%S"),
            name
        ));
        let mut file = std::fs::OpenOptions::new();
        file.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            file.mode(0o600);
        }
        use std::io::Write;
        file.open(&path)?.write_all(&bytes)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn account_probe_requires_positive_evidence() {
        let (mut page, _guard) = testing::fixture("<h1>Profile</h1>").unwrap();
        let script = format!(
            "(location => {})({{hostname:'www.tixr.com',pathname:'/home/profile'}})",
            include_str!("../assets/account.js")
        );
        assert_eq!(page.eval(&script).unwrap(), "loading");
        page.eval(r#"document.body.innerHTML='<iframe srcdoc="" src="https://captcha.invalid/"></iframe>'"#).unwrap();
        assert_eq!(page.eval(&script).unwrap(), "challenge");
        page.eval("document.body.innerHTML='<button action=login>Log In</button>'")
            .unwrap();
        assert_eq!(page.eval(&script).unwrap(), "signed_out");
        page.eval("document.body.innerHTML='<button action=editEmail>Edit email</button><button action=editPassword>Edit password</button>'").unwrap();
        assert_eq!(page.eval(&script).unwrap(), "signed_in");
        page.eval("document.body.innerHTML='<button action=logout>Log out</button><button action=editEmail hidden>Edit</button><button action=editPassword>Edit password</button><input type=password>'").unwrap();
        assert_eq!(page.eval(&script).unwrap(), "signed_in");
    }
    #[test]
    fn selects_only_the_requested_event_and_collection() {
        let desired = url::Url::parse("https://www.tixr.com/groups/us/events/phila?COL=2").unwrap();
        assert!(matches_event_page(
            &desired,
            "https://www.tixr.com/groups/us/events/phila?A=L&COL=2"
        ));
        assert!(!matches_event_page(
            &desired,
            "https://www.tixr.com/groups/eu/events/madrid?COL=2"
        ));
        assert!(!matches_event_page(
            &desired,
            "https://www.tixr.com/groups/us/events/phila?COL=3"
        ));
    }
    #[test]
    fn checks_real_tixr_hostname() {
        assert!(is_tixr("https://www.tixr.com/a"));
        assert!(!is_tixr("https://www.tixr.com.evil.invalid/"));
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    pub struct ChromeGuard {
        child: std::process::Child,
        _profile: tempfile::TempDir,
    }
    impl Drop for ChromeGuard {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    pub fn fixture(html: &str) -> Result<(Browser, ChromeGuard)> {
        let executable = std::env::var("TIXR_TEST_CHROME").context("TIXR_TEST_CHROME 필요")?;
        let profile = tempfile::tempdir()?;
        let child = Command::new(executable)
            .arg("--headless=new")
            .arg("--no-first-run")
            .arg("--disable-dev-shm-usage")
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .arg("about:blank")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let mut guard = ChromeGuard {
            child,
            _profile: profile,
        };
        let active = guard._profile.path().join("DevToolsActivePort");
        for _ in 0..600 {
            if active.exists() {
                break;
            }
            if let Some(status) = guard.child.try_wait()? {
                bail!("테스트 Chrome이 준비되기 전에 종료되었습니다: {status}");
            }
            thread::sleep(Duration::from_millis(100));
        }
        let port: u16 = std::fs::read_to_string(active)?
            .lines()
            .next()
            .context("포트 없음")?
            .parse()?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let pages = loop {
            match targets(port) {
                Ok(pages) if pages.iter().any(|p| p.kind == "page") => break pages,
                result if Instant::now() >= deadline => {
                    bail!("테스트 Chrome 탭 준비 시간 초과: {result:?}");
                }
                _ => thread::sleep(Duration::from_millis(200)),
            }
        };
        let target = pages
            .iter()
            .find(|p| p.kind == "page")
            .context("테스트 탭 없음")?;
        let mut browser =
            Browser::from_target(target, port, pages.iter().map(|p| p.id.clone()).collect())?;
        let tree = browser.call("Page.getFrameTree", json!({}))?;
        browser.call(
            "Page.setDocumentContent",
            json!({"frameId":tree["frameTree"]["frame"]["id"],"html":html}),
        )?;
        Ok((browser, guard))
    }
}
