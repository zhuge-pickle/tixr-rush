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
        state.config_path = path.display().to_string();
        state.reload = reload;
        state.auto_pay = auto_pay;
    }
    let mut engine = Engine::new(cfg.clone(), shared.clone())?;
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
                engine.stop();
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
    browser::open_control(&cfg, &ui_url)?;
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
            if last_client.elapsed() > Duration::from_secs(20) {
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
