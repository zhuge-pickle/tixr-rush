#!/usr/bin/env python3
"""tixr_rush.py - Riftbound Regional Madrid (Tixr) 구매 보조 스크립트.

* 본인 Chrome(전용 프로필, 로그인/결제수단 저장 완료)에 CDP로 붙어서 동작합니다.
* 정각까지 대기 -> 낮은 속도로 새로고침 -> Build Your Experience 열림 감지 -> 배지/메인이벤트/프리미엄 담기
  -> 결제 버튼 직전에서 멈춤(기본). --auto-pay 를 주면 마지막 버튼도 누릅니다(본인 선택).
* 캡차 풀기/우회, 숨은 API 호출, 병렬 세션, 요청 폭주는 하지 않습니다.
  DataDome 챌린지나 대기열(Waiting Room)이 보이면 자동화를 멈추고 소리로 알립니다.
"""
from __future__ import annotations

import argparse
import datetime as dt
import os
import platform
import re
import socket
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from zoneinfo import ZoneInfo

try:
    import yaml
except ImportError:  # pragma: no cover
    sys.exit("pyyaml 이 없습니다: pip install -r requirements.txt")

KST = ZoneInfo("Asia/Seoul")
HERE = Path(__file__).resolve().parent
LOG_DIR = HERE / "logs"
IS_MAC = platform.system() == "Darwin"

FINAL_RE = re.compile(
    r"^\s*(pay\b|pay now|place (your )?order|complete (my |your )?(purchase|order)|purchase\b|"
    r"confirm (and )?(pay|purchase|order)|submit (order|payment)|buy now)", re.I)
ADVANCE_RE = re.compile(
    r"^\s*(continue|next|proceed|check ?out|add to cart(\s*(&|and)\s*proceed)?|"
    r"i agree.{0,6}check ?out|save (and|&) continue|go to check ?out|review order)", re.I)
ADD_RE = re.compile(r"^\s*(\+|add|plus|increase|increment|select|choose|get)\b|\+", re.I)
SKIP_RE = re.compile(r"^\s*(no,? thanks|no thank you|skip|not now|maybe later)", re.I)
CAPTCHA_FRAME_RE = re.compile(r"captcha-delivery\.com|datadome", re.I)
QUEUE_TEXT_RE = re.compile(
    r"(waiting room|you(’|')?re (now )?in line|you are (now )?in line|estimated wait|"
    r"do not refresh|don(’|')?t refresh)", re.I)
CAPTCHA_TEXT_RE = re.compile(r"(verify you are (a )?human|are you a robot|press (&|and) hold|slide to complete)", re.I)
NOT_TERMS_RE = re.compile(r"(marketing|newsletter|promotion|updates|offers|subscribe|sms|text me)", re.I)
TERMS_LABEL_RE = re.compile(r"(agree|terms|policy|policies|conditions|waiver|consent|18)", re.I)

# ---------------------------------------------------------------- logging
_LOG_FH = None
_CLOCK_OFFSET = 0.0  # true_time - local_time (seconds)


def true_now() -> float:
    return time.time() + _CLOCK_OFFSET


def stamp() -> str:
    return dt.datetime.fromtimestamp(true_now(), KST).strftime("%H:%M:%S.%f")[:-3]


def log(msg: str) -> None:
    line = f"[{stamp()} KST] {msg}"
    print(line, flush=True)
    if _LOG_FH:
        _LOG_FH.write(line + "\n")
        _LOG_FH.flush()


def init_log(tag: str) -> Path:
    global _LOG_FH
    LOG_DIR.mkdir(exist_ok=True)
    p = LOG_DIR / f"{tag}_{dt.datetime.now(KST):%Y%m%d_%H%M%S}.log"
    _LOG_FH = open(p, "a", encoding="utf-8")
    return p


# ---------------------------------------------------------------- alerts
def alert(say_text: str, loud: bool = True) -> None:
    log(f"ALERT: {say_text}")
    if IS_MAC:
        if loud:
            subprocess.Popen(["afplay", "/System/Library/Sounds/Glass.aiff"])
        subprocess.Popen(["say", say_text])
        subprocess.Popen(["osascript", "-e", 'tell application "Google Chrome" to activate'],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        print("\a", end="", flush=True)


def wait_user(msg: str) -> None:
    log(f"WAIT: {msg}  -> 해결 후 터미널에서 Enter")
    try:
        input()
    except EOFError:
        time.sleep(5)


# ---------------------------------------------------------------- clock sync
def sntp_offset(host: str = "time.apple.com", timeout: float = 2.5) -> float | None:
    """true - local (초). 표준 SNTP 4-timestamp 계산."""
    NTP_DELTA = 2208988800
    pkt = b"\x1b" + 47 * b"\0"
    try:
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        s.settimeout(timeout)
        t0 = time.time()
        s.sendto(pkt, (host, 123))
        data, _ = s.recvfrom(512)
        t3 = time.time()
        s.close()
        f = struct.unpack("!12I", data[:48])
        t1 = f[8] - NTP_DELTA + f[9] / 2**32
        t2 = f[10] - NTP_DELTA + f[11] / 2**32
        return ((t1 - t0) + (t2 - t3)) / 2
    except Exception as e:  # noqa: BLE001
        log(f"SNTP({host}) 실패: {e}")
        return None


def http_date_offset(url: str, n: int = 3) -> float | None:
    """서버 Date 헤더 기준 오프셋(해상도 1초). 403(DataDome)이어도 헤더는 옴."""
    from email.utils import parsedate_to_datetime
    vals = []
    for _ in range(n):
        req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "Mozilla/5.0"})
        t0 = time.time()
        try:
            try:
                r = urllib.request.urlopen(req, timeout=5)
                hdr = r.headers
            except urllib.error.HTTPError as e:
                hdr = e.headers
            t1 = time.time()
            d = parsedate_to_datetime(hdr["Date"]).timestamp()
            vals.append(d + 0.5 - (t0 + t1) / 2)  # Date는 초 내림 → +0.5 로 중앙 보정
        except Exception as e:  # noqa: BLE001
            log(f"HTTP Date 실패: {e}")
        time.sleep(0.4)
    return sum(vals) / len(vals) if vals else None


def sync_clock(url: str) -> float:
    global _CLOCK_OFFSET
    ntp = sntp_offset() or sntp_offset("time.google.com")
    http = http_date_offset("https://www.tixr.com/")
    log(f"시계 오프셋  NTP={'%.3fs' % ntp if ntp is not None else 'N/A'}  "
        f"Tixr Date헤더={'%.3fs (±0.5s)' % http if http is not None else 'N/A'}  (양수=내 시계가 느림)")
    if ntp is not None:
        _CLOCK_OFFSET = ntp
        if http is not None and abs(ntp - http) > 1.5:
            log("경고: NTP와 Tixr 서버 시간이 1.5초 넘게 다릅니다. 맥 시스템 설정 > 날짜 및 시간 > 자동 설정 확인!")
    elif http is not None:
        _CLOCK_OFFSET = http
    else:
        log("경고: 시계 동기화 실패. 로컬 시계를 그대로 사용합니다.")
    return _CLOCK_OFFSET


def sleep_until(target_true: float) -> None:
    """true-time 기준 target 까지 대기 (마지막 50ms는 busy-wait)."""
    mono_target = time.perf_counter() + (target_true - true_now())
    while True:
        rem = mono_target - time.perf_counter()
        if rem <= 0:
            return
        time.sleep(0.5 if rem > 1 else (rem - 0.05 if rem > 0.06 else 0))


def parse_target(s: str) -> float:
    s = str(s).strip()
    if s.startswith("+"):
        return true_now() + float(s[1:].rstrip("s"))
    d = dt.datetime.fromisoformat(s)
    if d.tzinfo is None:
        d = d.replace(tzinfo=KST)
    return d.timestamp()


# ---------------------------------------------------------------- browser
def chrome_path(cfg: dict) -> str:
    if cfg.get("chrome_path"):
        return os.path.expanduser(cfg["chrome_path"])
    if IS_MAC:
        return "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    for c in ("google-chrome", "chromium", "chromium-browser"):
        from shutil import which
        if which(c):
            return which(c)  # type: ignore[return-value]
    sys.exit("Chrome 경로를 찾을 수 없음: config.yaml 의 chrome_path 지정")


def port_open(port: int) -> bool:
    with socket.socket() as s:
        s.settimeout(0.3)
        return s.connect_ex(("127.0.0.1", port)) == 0


def ensure_chrome(cfg: dict, url: str | None = None) -> None:
    port = int(cfg["chrome_debug_port"])
    if port_open(port):
        return
    prof = os.path.expanduser(cfg["profile_dir"])
    Path(prof).mkdir(parents=True, exist_ok=True)
    args = [chrome_path(cfg), f"--remote-debugging-port={port}", f"--user-data-dir={prof}",
            "--no-first-run", "--no-default-browser-check"]
    if cfg.get("chrome_extra_args"):
        args += list(cfg["chrome_extra_args"])
    if url:
        args.append(url)
    log(f"Chrome 실행: 프로필={prof} 포트={port}")
    subprocess.Popen(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    for _ in range(60):
        if port_open(port):
            return
        time.sleep(0.25)
    sys.exit("Chrome 디버그 포트가 열리지 않았습니다. 기존 Chrome(같은 프로필)을 모두 종료하고 다시 실행하세요.")


def connect(cfg: dict):
    from playwright.sync_api import sync_playwright
    pw = sync_playwright().start()
    browser = pw.chromium.connect_over_cdp(f"http://127.0.0.1:{int(cfg['chrome_debug_port'])}")
    ctx = browser.contexts[0] if browser.contexts else browser.new_context()
    page = next((p for p in ctx.pages if "tixr.com" in p.url), None) or (ctx.pages[0] if ctx.pages else ctx.new_page())
    page.bring_to_front()
    _KNOWN_PAGES.update(ctx.pages)
    return pw, browser, ctx, page


# ---------------------------------------------------------------- page helpers
def shot(page, name: str) -> None:
    try:
        LOG_DIR.mkdir(exist_ok=True)
        page.screenshot(path=str(LOG_DIR / f"{dt.datetime.now(KST):%H%M%S}_{name}.png"))
    except Exception:  # noqa: BLE001
        pass


def body_text(page) -> str:
    try:
        return page.inner_text("body", timeout=1500)
    except Exception:  # noqa: BLE001
        return ""


def classify(page) -> str:
    """captcha | queue | final | other"""
    try:
        for f in page.frames:
            if CAPTCHA_FRAME_RE.search(f.url or ""):
                return "captcha"
        if CAPTCHA_FRAME_RE.search(page.url):
            return "captcha"
    except Exception:  # noqa: BLE001
        pass
    txt = body_text(page)
    if CAPTCHA_TEXT_RE.search(txt) and len(txt) < 600:
        return "captcha"
    if QUEUE_TEXT_RE.search(txt):
        return "queue"
    if find_clickable(page, FINAL_RE):
        return "final"
    return "other"


def find_clickable(page, regex, max_scan: int = 12):
    for role in ("button", "link"):
        try:
            loc = page.get_by_role(role, name=regex)
            n = min(loc.count(), max_scan)
        except Exception:  # noqa: BLE001
            continue
        for i in range(n):
            el = loc.nth(i)
            try:
                if el.is_visible() and el.is_enabled():
                    return el
            except Exception:  # noqa: BLE001
                continue
    return None


def experience_state(page, card_re: str) -> dict:
    """Build Your Experience 카드 상태 (DOM 읽기만, 요청 없음)."""
    js = """
    (re) => {
      const rx = new RegExp(re, 'i');
      const all = [...document.querySelectorAll('body *')].filter(e => e.children.length === 0 && rx.test(e.textContent||''));
      if (!all.length) return {found:false};
      let el = all[0], soon = false, clickable = false, txt='';
      let cur = el;
      for (let i=0;i<5 && cur;i++){
        const t = (cur.innerText||'');
        if (i>0 && (/side events/i.test(t) || t.length>400)) break;   // 다른 카드까지 섞이기 전까지만 본다
        if (/available soon|coming soon|not yet on sale|on sale (soon|at)/i.test(t)) soon = true;
        if (cur.matches && cur.matches('button,a,[role=button]') && !cur.disabled && cur.getAttribute('aria-disabled')!=='true') clickable = true;
        txt = t.slice(0,160);
        cur = cur.parentElement;
      }
      return {found:true, soon, clickable, txt};
    }"""
    try:
        return page.evaluate(js, card_re)
    except Exception as e:  # noqa: BLE001
        return {"found": False, "err": str(e)}


def side_events_found(page) -> bool:
    return bool(re.search(r"side events", body_text(page), re.I))


def logged_in_guess(page) -> str:
    try:
        if find_clickable(page, re.compile(r"^\s*(log ?in|sign ?in)\s*$", re.I)):
            return "로그인 안 됨(Log In 버튼 보임)"
        return "로그인 된 것으로 보임(Log In 버튼 없음)"
    except Exception:  # noqa: BLE001
        return "알 수 없음"


def click(page, el, what: str) -> None:
    log(f"CLICK: {what}")
    try:
        el.click(timeout=3000)
    except Exception as e:  # noqa: BLE001
        log(f"  일반 클릭 실패({e.__class__.__name__}) → force 클릭")
        el.click(timeout=3000, force=True)


_KNOWN_PAGES: set = set()


def newest_page(ctx, page):
    """클릭으로 *새로* 열린 탭이 있을 때만 전환 (기존 탭들은 건드리지 않음)."""
    fresh = [p for p in ctx.pages if p not in _KNOWN_PAGES]
    _KNOWN_PAGES.update(ctx.pages)
    if fresh:
        np = fresh[-1]
        log(f"새 탭 감지 → 전환: {np.url}")
        np.bring_to_front()
        return np
    return page


# ---------------------------------------------------------------- builder actions
FIELD_MAP = [  # (key, regex) - 위에서부터 우선 매칭
    ("play_riftbound_email", r"play ?riftbound|riftbound.*e-?mail"),
    ("riot_id", r"riot ?(id|account|name)|game name|riot"),
    ("first_name", r"first ?name|given name"),
    ("last_name", r"last ?name|surname|family name"),
    ("full_name", r"(full|will ?call|attendee|badge|ticket ?holder).{0,12}name|^\s*name\s*\*?$"),
    ("email", r"e-?mail"),
    ("phone", r"phone|mobile"),
]


def fill_fields(page, att: dict) -> bool:
    values = dict(att)
    values["full_name"] = f"{att.get('first_name', '')} {att.get('last_name', '')}".strip()
    did = False
    for key, rx in FIELD_MAP:
        val = values.get(key)
        if not val:
            continue
        pat = re.compile(rx, re.I)
        for getter in (page.get_by_label, page.get_by_placeholder):
            try:
                loc = getter(pat)
                for i in range(min(loc.count(), 4)):
                    el = loc.nth(i)
                    if not (el.is_visible() and el.is_editable()):
                        continue
                    if el.evaluate("e => e.tagName") not in ("INPUT", "TEXTAREA"):
                        continue
                    if el.input_value() == "":
                        el.fill(str(val))
                        log(f"FILL: {key}")
                        did = True
            except Exception:  # noqa: BLE001
                continue
    return did


def tick_terms(page) -> bool:
    did = False
    try:
        boxes = page.locator("input[type=checkbox]")
        for i in range(min(boxes.count(), 8)):
            b = boxes.nth(i)
            if not b.is_visible() or b.is_checked():
                continue
            label = ""
            try:
                label = b.evaluate("e => (e.closest('label')||e.parentElement||e).innerText || e.getAttribute('aria-label') || ''")
            except Exception:  # noqa: BLE001
                pass
            if TERMS_LABEL_RE.search(label or "") and not NOT_TERMS_RE.search(label or ""):
                b.check(force=True)
                log(f"CHECK: {label.strip()[:60]!r}")
                did = True
    except Exception:  # noqa: BLE001
        pass
    return did


def select_item(page, item_re: str, others: list[str], qty: int, tag: str) -> bool:
    """항목 텍스트 주변 컨테이너에서 수량 +/선택 컨트롤을 찾아 조작."""
    try:
        txt_loc = page.get_by_text(re.compile(item_re, re.I))
        n = txt_loc.count()
    except Exception:  # noqa: BLE001
        return False
    for i in range(min(n, 6)):
        t = txt_loc.nth(i)
        try:
            if not t.is_visible():
                continue
        except Exception:  # noqa: BLE001
            continue
        for level in range(1, 8):
            cont = t.locator(f"xpath=ancestor::*[{level}]")
            try:
                ctext = cont.inner_text(timeout=800)
            except Exception:  # noqa: BLE001
                break
            sel = cont.locator("select")
            num = cont.locator("input[type=number]")
            add = cont.get_by_role("button", name=ADD_RE)
            cb = cont.locator("input[type=checkbox],input[type=radio]")
            counts = [x.count() for x in (sel, num, add, cb)]
            total = sum(counts)
            if total == 0:
                continue  # 컨트롤이 아직 없음 → 한 단계 위로
            if total > 1 and any(re.search(o, ctext, re.I) for o in others):
                break  # 다른 항목 컨트롤까지 섞임 → 모호, 폴백으로
            if counts[0] and sel.first.is_visible():
                try:
                    sel.first.select_option(str(qty))
                    log(f"SELECT {tag}: qty={qty}")
                    return True
                except Exception:  # noqa: BLE001
                    pass
            if counts[1] and num.first.is_visible():
                num.first.fill(str(qty))
                log(f"FILL {tag}: qty={qty}")
                return True
            for j in range(min(counts[2], 3)):
                b = add.nth(j)
                if b.is_visible() and b.is_enabled():
                    for _ in range(qty):
                        click(page, b, f"{tag} 추가(+)")
                        time.sleep(0.15)
                    return True
            if counts[3] and cb.first.is_visible():
                if not cb.first.is_checked():
                    cb.first.check(force=True)
                    log(f"CHECK {tag}")
                return True
        # 5) 마지막 수단: 텍스트 자체 클릭(카드형 선택 UI)
        try:
            click(page, t, f"{tag} 텍스트(카드) 클릭")
            return True
        except Exception:  # noqa: BLE001
            continue
    return False


# ---------------------------------------------------------------- flows
def dry_run(cfg: dict, target_true: float) -> None:
    log("=== DRY-RUN (클릭/구매 없음) ===")
    log(f"오픈까지: {target_true - true_now():.1f}초  (목표 {dt.datetime.fromtimestamp(target_true, KST):%Y-%m-%d %H:%M:%S} KST)")
    ensure_chrome(cfg, cfg["event_url"])
    pw, browser, ctx, page = connect(cfg)
    log(f"로그인 상태 추정(현재 탭): {logged_in_guess(page)}")
    resp = page.goto(cfg["event_url"], wait_until="domcontentloaded", timeout=30000)
    log(f"HTTP {resp.status if resp else '?'}  url={page.url}")
    page.wait_for_timeout(1500)
    state = classify(page)
    log(f"페이지 상태: {state}")
    if state == "captcha":
        alert("captcha. 직접 풀어 주세요", loud=False)
        wait_user("DataDome 확인을 수동으로 통과")
        page.wait_for_timeout(1000)
    es = experience_state(page, cfg["text"]["experience_card"])
    log(f"'Build Your Experience' 카드: {es}")
    log(f"'Side Events' 카드 발견: {side_events_found(page)}")
    log(f"로그인 상태 추정: {logged_in_guess(page)}")
    shot(page, "dryrun")
    if not es.get("found"):
        log("판정: 카드를 못 찾음 → 캡차/로그인/페이지 문구 확인 필요 (오픈 전엔 'Available Soon' 카드가 보여야 정상)")
    elif es.get("soon"):
        log("판정: Build Your Experience 가 Available Soon 상태 — 오픈 전이라 정상")
    else:
        log("판정: 이미 열려 있음(!) — 라이브로 바로 진행 가능")
    log("DRY-RUN 종료. 브라우저는 그대로 둡니다.")


def live(cfg: dict, target_true: float, auto_pay: bool, no_reload: bool = False) -> None:
    items = cfg["items"]
    texts = cfg["text"]
    ensure_chrome(cfg, cfg["event_url"])
    pw, browser, ctx, page = connect(cfg)
    log(f"로그인 상태 추정: {logged_in_guess(page)}")
    if not page.url.startswith("https://www.tixr.com"):
        page.goto(cfg["event_url"], wait_until="domcontentloaded", timeout=30000)
    rem = target_true - true_now()
    log(f"대기 시작. 오픈까지 {rem:.1f}초. 시작 시 새로고침 {cfg['lead_seconds']}초 전.")
    if rem > 600:
        alert("오픈까지 10분 넘게 남았습니다. 시간을 확인하세요", loud=False)
    sleep_until(target_true - float(cfg["lead_seconds"]))
    log("=== 폴링 시작 ===" + ("  [--no-reload: 새로고침은 직접 하세요! 열림은 자동 감지]" if no_reload else ""))
    if no_reload:
        sleep_until(target_true)
        alert("지금 새로고침하세요", loud=False)

    interval = max(1.0, float(cfg["reload_interval"]))
    t_start = time.time()
    reloads = 0
    last_reload = 0.0
    while True:
        if time.time() - t_start > float(cfg["max_total_seconds"]) or reloads > int(cfg["max_reloads"]):
            alert("안전 제한에 도달해 중단합니다. 수동으로 진행하세요")
            return
        st = classify(page)
        if st == "captcha":
            alert("captcha. 직접 풀어 주세요")
            wait_user("DataDome 챌린지를 직접 통과")
            continue
        if st == "queue":
            alert("queue. 대기열입니다. 새로고침하지 말고 기다리세요")
            wait_user("대기열 통과(구매 화면이 보이면) ")
            continue
        es = experience_state(page, texts["experience_card"])
        if es.get("found") and not es.get("soon"):
            log(f"열림 감지: {es}")
            break
        if (not no_reload) and true_now() >= target_true - float(cfg["lead_seconds"]) and time.time() - last_reload >= interval:
            last_reload = time.time()
            reloads += 1
            try:
                resp = page.reload(wait_until="domcontentloaded", timeout=15000)
                status = resp.status if resp else 0
                log(f"reload #{reloads} status={status} card={'found' if es.get('found') else 'none'} soon={es.get('soon')}")
                if status in (403, 429):
                    alert("captcha or rate limit. 확인하세요")
                    wait_user("챌린지/차단 해소 후")
            except Exception as e:  # noqa: BLE001
                log(f"reload 오류: {e.__class__.__name__}")
        time.sleep(0.25)

    shot(page, "opened")
    # --- Build Your Experience 진입
    btn = find_clickable(page, re.compile(texts["experience_card"], re.I))
    n_before = len(ctx.pages)
    if btn:
        click(page, btn, "Build Your Experience")
    else:
        el = page.get_by_text(re.compile(texts["experience_card"], re.I)).first
        click(page, el, "Build Your Experience(텍스트)")
    page.wait_for_timeout(400)
    page = newest_page(ctx, page)

    run_builder(cfg, ctx, page, auto_pay)


def run_builder(cfg: dict, ctx, page, auto_pay: bool) -> None:
    items, texts, att = cfg["items"], cfg["text"], cfg.get("attendee", {})
    wanted = [("badge", texts["badge"], int(items.get("badge_qty", 1)))]
    if items.get("main_event"):
        wanted.append(("main_event", texts["main_event"], 1))
    if items.get("premium_upgrade"):
        wanted.append(("premium", texts["premium"], 1))
    all_res = [w[1] for w in wanted]
    done: set[str] = set()
    last_progress = time.time()
    last_adv = 0.0
    t_begin = time.time()
    log(f"빌더 진행: {[w[0] for w in wanted]}  auto_pay={auto_pay}")
    while time.time() - t_begin < float(cfg["max_total_seconds"]):
        page = newest_page(ctx, page)
        st = classify(page)
        if st == "captcha":
            alert("captcha. 직접 풀어 주세요")
            wait_user("DataDome 챌린지 통과")
            last_progress = time.time()
            continue
        if st == "queue":
            alert("queue. 대기열입니다. 기다리세요")
            wait_user("대기열 통과")
            last_progress = time.time()
            continue
        if st == "final":
            fb = find_clickable(page, FINAL_RE)
            shot(page, "final")
            missing = [k for k, _, _ in wanted if k not in done]
            if missing:
                log(f"주의: 선택 완료 표시가 안 된 항목: {missing} (화면에서 직접 확인!)")
            if auto_pay:
                alert("자동 결제 버튼을 누릅니다", loud=False)
                click(page, fb, "FINAL PAY (--auto-pay)")
                page.wait_for_timeout(2500)
                shot(page, "after_pay")
                alert("결제 버튼을 눌렀습니다. 결과를 확인하세요")
            else:
                alert("결제 직전입니다. 내용을 확인하고 직접 결제 버튼을 누르세요")
            return
        acted = False
        if fill_fields(page, att):
            acted = True
        for key, rx, qty in wanted:
            if key in done:
                continue
            others = [r for r in all_res if r != rx]
            if select_item(page, rx, others, qty, key):
                done.add(key)
                acted = True
        if items.get("accept_terms", True) and tick_terms(page):
            acted = True
        if time.time() - last_adv > 1.0:
            adv = find_clickable(page, ADVANCE_RE)
            if not adv and items.get("skip_other_addons", True):
                adv = find_clickable(page, SKIP_RE)
            if adv:
                click(page, adv, f"진행: {(adv.inner_text() or '').strip()[:40]!r}")
                last_adv = time.time()
                acted = True
                page.wait_for_timeout(500)
        if acted:
            last_progress = time.time()
            time.sleep(0.2)
        else:
            time.sleep(0.25)
            if time.time() - last_progress > float(cfg["step_timeout"]):
                shot(page, "stuck")
                alert("멈췄습니다. 화면을 직접 이어서 진행하세요")
                wait_user("직접 진행 후 스크립트를 이어가려면(또는 Ctrl+C 로 종료)")
                last_progress = time.time()
    alert("시간 제한. 수동으로 진행하세요")


def setup(cfg: dict) -> None:
    init_log("setup")
    ensure_chrome(cfg, "https://www.tixr.com/login")
    print("""
== 셋업 모드 ==
열린 Chrome(전용 프로필)에서:
 1) Tixr 로그인 (이메일/Apple/Google 중 하나. 라이브에서도 같은 방식 사용)
 2) 우측 상단 이니셜 > Account > Payment Methods > 'Add new payment method' 로 카드 저장 + 'Use as default'
 3) 이벤트 페이지를 열어 DataDome 확인이 뜨면 직접 통과
 4) 프로필(이름/전화번호) 저장
 5) 이 Chrome 창은 닫지 말고 그대로 두세요(닫아도 쿠키는 프로필에 저장되어 라이브 때 자동 재실행됨)
""")


def load_cfg(path: str) -> dict:
    p = Path(path)
    if not p.exists():
        sys.exit(f"{path} 가 없습니다. cp config.example.yaml config.yaml 후 수정하세요.")
    cfg = yaml.safe_load(p.read_text(encoding="utf-8"))
    return cfg


def main() -> None:
    ap = argparse.ArgumentParser(description="Tixr 구매 보조 (결제 직전까지)")
    ap.add_argument("--config", default=str(HERE / "config.yaml"))
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--setup", action="store_true", help="전용 Chrome만 열기 (로그인/카드 저장용)")
    g.add_argument("--dry-run", action="store_true", help="실페이지 로드·카드 탐지·시계 동기화만 (클릭 없음)")
    ap.add_argument("--target", help="오픈 시각 ISO8601 또는 '+30'(지금부터 30초) — config 의 target_time 덮어씀")
    ap.add_argument("--auto-pay", action="store_true",
                    help="마지막 결제 버튼까지 스크립트가 클릭 (기본: 직전에서 멈춤). 본인 책임 하에 사용")
    ap.add_argument("--no-reload", action="store_true",
                    help="스크립트가 새로고침하지 않음(사람이 정각에 F5). 열림 감지·담기만 자동 — 봇 신호 최소화")
    ap.add_argument("--clock-only", action="store_true", help="시계 동기화 결과만 출력하고 종료")
    a = ap.parse_args()

    cfg = load_cfg(a.config)
    if a.clock_only:
        init_log("clock")
        sync_clock(cfg["event_url"])
        log(f"보정된 현재시각: {dt.datetime.fromtimestamp(true_now(), KST):%Y-%m-%d %H:%M:%S.%f} KST")
        return
    if a.setup:
        return setup(cfg)
    init_log("dryrun" if a.dry_run else "live")
    sync_clock(cfg["event_url"])
    target = parse_target(a.target or cfg["target_time"])
    if a.dry_run:
        return dry_run(cfg, target)
    if a.auto_pay:
        log("!!! --auto-pay: 마지막 결제 버튼도 자동 클릭합니다 !!!")
    live(cfg, target, a.auto_pay, a.no_reload)
    log("스크립트 종료. 브라우저는 열려 있습니다.")


if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        log("사용자 중단(Ctrl+C). 브라우저는 그대로 둡니다.")
