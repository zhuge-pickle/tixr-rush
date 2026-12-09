use crate::{
    browser, clock,
    config::{self, Config, Settings},
    flow::{self, Engine, Shared, State},
};
use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::json;
use std::{
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tiny_http::{Header, Method, Response, Server, StatusCode};

enum Command {
    Arm {
        target: Option<String>,
        reload: bool,
        auto_pay: bool,
    },
    Stop,
    Resume,
    Open,
    NewWindow(mpsc::Sender<std::result::Result<(), String>>),
    Save {
        settings: Box<Settings>,
        reply: mpsc::Sender<std::result::Result<(), String>>,
    },
}
#[derive(Default, Deserialize)]
struct Arm {
    target: Option<String>,
    #[serde(default)]
    reload: bool,
    #[serde(default)]
    auto_pay: bool,
}

fn send_response(request: tiny_http::Request, code: u16, body: String, content_type: &str) {
    let mut response = Response::from_string(body).with_status_code(StatusCode(code));
    for (key, value) in [
        ("Content-Type", content_type),
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        (
            "Content-Security-Policy",
            "default-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'",
        ),
    ] {
        response.add_header(Header::from_bytes(key, value).unwrap());
    }
    let _ = request.respond(response);
}
fn authorized(request: &tiny_http::Request, token: &str, host: &str) -> bool {
    let get = |name: &str| {
        request
            .headers()
            .iter()
            .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
            .map(|h| h.value.as_str())
    };
    get("Host") == Some(host)
        && get("X-Tixr-Token") == Some(token)
        && get("Origin").is_none_or(|origin| origin == format!("http://{host}"))
}

fn desktop_warning(message: &str) {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "linux")]
    let mut child = Command::new("notify-send");
    #[cfg(target_os = "linux")]
    child.args(["--urgency=critical", "Tixr Rush", message]);
    #[cfg(target_os = "macos")]
    let mut child = Command::new("osascript");
    #[cfg(target_os = "macos")]
    child.args([
        "-e",
        "on run argv\n display notification (item 1 of argv) with title \"Tixr Rush\"\nend run",
        message,
    ]);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Ok(mut child) = child
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn start_health_checks(shared: Shared, port: u16) -> mpsc::SyncSender<()> {
    let (wake, recheck) = mpsc::sync_channel(1);
    let windows = shared.clone();
    thread::spawn(move || {
        loop {
            let start = Instant::now();
            let (id, event, checkout) = {
                let s = windows.lock().unwrap();
                (s.target_id.clone(), s.event_url.clone(), s.checkout_started)
            };
            let current = browser::window_state(port, &id, &event, checkout);
            let changed = {
                let mut s = windows.lock().unwrap();
                let changed = s.target_id == id && s.window_status == "open" && current != "open";
                if s.target_id == id {
                    s.window_status = current.into();
                    s.window_checked_ms = clock::now_ms();
                }
                changed
            };
            if changed {
                desktop_warning(
                    "예매 창 연결을 확인하세요. 제어창에서 예매 새 창 열기를 누를 수 있습니다.",
                );
            }
            thread::sleep(Duration::from_secs(1).saturating_sub(start.elapsed()));
        }
    });
    thread::spawn(move || {
        loop {
            let start = Instant::now();
            let current = browser::account_state(port).unwrap_or_else(|_| "unknown".into());
            let changed = {
                let mut s = shared.lock().unwrap();
                let changed = s.login_status != current && current != "signed_in";
                s.login_status = current.clone();
                s.login_checked_ms = clock::now_ms();
                changed
            };
            if changed {
                desktop_warning(if current == "signed_out" {
                    "Tixr 로그인이 필요합니다. 예매 창에서 로그인하세요."
                } else if current == "challenge" {
                    "Tixr 사람 확인이 필요합니다. 제어창의 계정 화면 열기를 누르세요."
                } else {
                    "Tixr 로그인 상태를 확인할 수 없습니다. 예매 창을 확인하세요."
                });
            }
            if matches!(
                recheck.recv_timeout(Duration::from_secs(60).saturating_sub(start.elapsed())),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        }
    });
    wake
}

pub fn serve(cfg: Config, path: PathBuf, reload: bool, auto_pay: bool) -> Result<()> {
    let server = Server::http("127.0.0.1:0").map_err(|e| anyhow!("제어창 서버 시작 실패: {e}"))?;
    let address = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| anyhow!("로컬 주소 없음"))?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let host = address.to_string();
    let ui_url = format!("http://{host}/#{token}");
    let shared: Shared = Arc::new(Mutex::new(State::new(&cfg)));
    {
        let mut state = shared.lock().unwrap();
        state.monitor_health = true;
        state.config_path = path.display().to_string();
        state.reload = reload;
        state.auto_pay = auto_pay;
    }
    let mut engine = Engine::new(cfg.clone(), shared.clone())?;
    shared.lock().unwrap().target_id = engine.browser.id.clone();
    let recheck = start_health_checks(shared.clone(), cfg.chrome_debug_port);
    let (sender, receiver) = mpsc::channel();
    let worker_state = shared.clone();
    let worker_path = path.clone();
    thread::spawn(move || {
        loop {
            while let Ok(command) = receiver.try_recv() {
                let result = match command {
                    Command::Arm {
                        target,
                        reload,
                        auto_pay,
                    } => engine.arm(target, reload, auto_pay),
                    Command::Stop => {
                        engine.stop();
                        Ok(())
                    }
                    Command::Resume => engine.resume(),
                    Command::Open => engine.browser.front(),
                    Command::NewWindow(reply) => {
                        let result = engine.open_new_window();
                        if result.is_ok() {
                            let _ = recheck.try_send(());
                        }
                        let _ =
                            reply.send(result.as_ref().map(|_| ()).map_err(ToString::to_string));
                        result
                    }
                    Command::Save { settings, reply } => {
                        let result = engine.update_settings(*settings, &worker_path);
                        let _ =
                            reply.send(result.as_ref().map(|_| ()).map_err(ToString::to_string));
                        result
                    }
                };
                if let Err(error) = result {
                    flow::status(&worker_state, "notice", error.to_string());
                }
            }
            if let Err(error) = engine.tick() {
                if worker_state.lock().unwrap().armed {
                    engine.stop();
                }
                flow::status(
                    &worker_state,
                    "error",
                    format!("브라우저 확인 필요: {error}"),
                );
                thread::sleep(Duration::from_secs(1));
            }
            thread::sleep(Duration::from_millis(400));
        }
    });
    let clock_state = shared.clone();
    thread::spawn(move || {
        loop {
            let clock = clock::sync();
            clock_state.lock().unwrap().clock = clock;
            thread::sleep(Duration::from_secs(60));
        }
    });
    let control_port = browser::open_control(&cfg, &ui_url)?;
    println!("제어창이 열렸습니다. 예약 버튼을 눌러 시작하세요. 종료: Ctrl+C");
    println!("설정: {}", path.display());
    let mut presets = Vec::new();
    for id in config::PRESET_IDS {
        let preset = config::preset(id)?;
        presets.push(json!({"id":id, "name":preset.name, "target_time":preset.target_time}));
    }
    let mut last_client = Instant::now();
    loop {
        let Some(mut request) = server
            .recv_timeout(Duration::from_secs(1))
            .map_err(|e| anyhow!(e))?
        else {
            if last_client.elapsed() > Duration::from_secs(20)
                && !browser::control_is_open(control_port, &host)
            {
                if shared.lock().unwrap().armed {
                    desktop_warning("제어창이 닫혀 자동 구매 예약이 중지됩니다.");
                }
                let _ = sender.send(Command::Stop);
                println!("제어창 연결이 끊겨 예약을 중지합니다. Chrome은 유지합니다.");
                return Ok(());
            }
            continue;
        };
        if request.url() == "/" && request.method() == &Method::Get {
            send_response(
                request,
                200,
                include_str!("../assets/app.html").into(),
                "text/html; charset=utf-8",
            );
            continue;
        }
        if !authorized(&request, &token, &host) {
            send_response(
                request,
                403,
                "권한 없음".into(),
                "text/plain; charset=utf-8",
            );
            continue;
        }
        last_client = Instant::now();
        if request.url() == "/api/status" && request.method() == &Method::Get {
            let mut value = serde_json::to_value(&*shared.lock().unwrap())?;
            value["now_ms"] = json!(clock::now_ms());
            value["presets"] = json!(presets);
            send_response(request, 200, value.to_string(), "application/json");
            continue;
        }
        if request.method() != &Method::Post {
            send_response(request, 405, "{}".into(), "application/json");
            continue;
        }
        let mut body = String::new();
        request.as_reader().take(4097).read_to_string(&mut body)?;
        if body.len() > 4096 {
            send_response(request, 413, "{}".into(), "application/json");
            continue;
        }
        if request.url() == "/api/account" {
            let (code, data) = match browser::open_account(cfg.chrome_debug_port) {
                Ok(()) => (200, json!({"ok":true})),
                Err(_) => (400, json!({"error":"예매용 Chrome을 먼저 열어 주세요."})),
            };
            send_response(request, code, data.to_string(), "application/json");
            continue;
        }
        if request.url() == "/api/new-window" {
            let (reply, answer) = mpsc::channel();
            sender.send(Command::NewWindow(reply))?;
            let result = answer
                .recv_timeout(Duration::from_secs(45))
                .unwrap_or_else(|_| Err("예매 창 연결 응답 시간이 초과되었습니다.".into()));
            let (code, data) = match result {
                Ok(()) => (200, json!({"ok":true})),
                Err(message) => (400, json!({"error":message})),
            };
            send_response(request, code, data.to_string(), "application/json");
            continue;
        }
        if request.url() == "/api/settings" {
            let result: Result<()> = (|| {
                let settings: Settings = serde_json::from_str(&body)?;
                let (reply, answer) = mpsc::channel();
                sender.send(Command::Save {
                    settings: Box::new(settings),
                    reply,
                })?;
                answer
                    .recv_timeout(Duration::from_secs(15))
                    .map_err(|_| anyhow!("저장 응답을 기다리고 있습니다. 화면 상태를 확인하세요."))?
                    .map_err(|message| anyhow!(message))
            })();
            let (code, response) = match result {
                Ok(()) => (200, json!({"ok":true})),
                Err(error) => (400, json!({"error":error.to_string()})),
            };
            send_response(request, code, response.to_string(), "application/json");
            continue;
        }
        let result: Result<Command> = match request.url() {
            "/api/arm" => serde_json::from_str::<Arm>(&body)
                .map(|a| Command::Arm {
                    target: a.target,
                    reload: a.reload,
                    auto_pay: a.auto_pay,
                })
                .map_err(Into::into),
            "/api/stop" => Ok(Command::Stop),
            "/api/resume" => Ok(Command::Resume),
            "/api/open" => Ok(Command::Open),
            _ => Err(anyhow!("지원하지 않는 요청")),
        };
        match result {
            Ok(command) => {
                sender.send(command)?;
                send_response(
                    request,
                    200,
                    json!({"ok":true}).to_string(),
                    "application/json",
                );
            }
            Err(error) => send_response(
                request,
                400,
                json!({"error":error.to_string()}).to_string(),
                "application/json",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::browser::testing::fixture;

    #[test]
    #[ignore = "requires TIXR_TEST_CHROME"]
    fn primary_clock_changes_at_the_exact_sale_boundary() {
        let directory = tempfile::tempdir().unwrap();
        let dashboard = directory.path().join("dashboard.html");
        std::fs::write(&dashboard, include_str!("../assets/app.html")).unwrap();
        let (mut page, _guard) = fixture("<!doctype html>").unwrap();
        page.navigate(url::Url::from_file_path(dashboard).unwrap().as_str())
            .unwrap();
        let sale = chrono::DateTime::parse_from_rfc3339("2026-12-09T23:00:00+09:00")
            .unwrap()
            .timestamp_millis();
        let mut initial =
            serde_json::to_value(super::State::new(&crate::config::Config::default())).unwrap();
        initial["presets"] = serde_json::json!([]);
        initial["now_ms"] = serde_json::json!(sale - 12_000);
        initial["target_ms"] = serde_json::json!(sale);
        let clock = page.eval(&format!("window.requestAnimationFrame=()=>0;render({initial});document.getElementById('clock').textContent")).unwrap();
        assert!(clock.as_str().unwrap().starts_with("00:00:"));
        for (now, expected_clock, expected_title) in [
            (sale - 90_061_007, "25:01:01.007", "오픈까지 남은 시간"),
            (sale - 1, "00:00:00.001", "오픈까지 남은 시간"),
            (sale, "23:00:00.000", "현재 시각 · KST"),
            (sale + 234, "23:00:00.234", "현재 시각 · KST"),
        ] {
            let value = page.eval(&format!("showClock({sale},{now});[document.getElementById('clock').textContent,document.getElementById('clock-title').textContent]")).unwrap();
            assert_eq!(value, serde_json::json!([expected_clock, expected_title]));
        }
    }
}
