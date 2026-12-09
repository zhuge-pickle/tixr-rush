# tixr-rush — Riftbound Regional Madrid (Tixr) 구매 보조

**English summary:** `tixr-rush` is a macOS helper that attaches to your own Google Chrome (a dedicated, pre-logged-in profile) over CDP and helps you check out timed ticket drops on Tixr. It syncs the clock (SNTP + the Tixr `Date` header), waits until the configured on-sale time, reloads at most once per second (or not at all with `--no-reload`, where you press F5 yourself), detects when "Build Your Experience" opens, selects the configured items by text, fills attendee fields from a local `config.yaml`, and **stops right before the final Pay button** unless you pass `--auto-pay`. It stops and alerts you on DataDome challenges or waiting rooms; it never solves or bypasses captchas, calls hidden APIs, or runs parallel sessions. Automation may violate Tixr's Terms of Use — use at your own risk. Local-AI prompt: [`AI_PROMPT.ko.md`](AI_PROMPT.ko.md). License: MIT.

> 🤖 **맥북의 로컬 AI(Claude Code / Cursor)에게 맡기려면 → [`AI_PROMPT.ko.md`](AI_PROMPT.ko.md) 내용을 붙여넣으세요.**
> AI가 필요한 참가자 정보를 채팅으로 질문하고 `config.yaml`에 직접 저장합니다. 영문 이름·성, 티켓 이메일, Riot ID, Play Riftbound 이메일이 필요하며 전화번호는 선택입니다. 로그인과 카드 등록은 브라우저에서 직접 진행하세요.

오픈: **2026-12-09 17:00:00 KST** (마드리드 09:00 CET). 구성: Standard Admission 배지 1 + Main Event + Premium Experience Upgrade.
스크립트는 **결제 버튼 직전까지** 진행하고 멈춥니다(기본). 마지막 클릭은 본인이.

## 0. 설치 (맥북, 1회)
```bash
cd ~/tixr-rush            # 압축 푼 폴더
python3 -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt     # playwright, pyyaml  (브라우저 다운로드 불필요: 내 Chrome 사용)
test -f config.yaml || cp config.example.yaml config.yaml  # 기존 설정 보존
```
Chrome 이 `/Applications/Google Chrome.app` 에 설치돼 있어야 합니다.
AI에게 셋업을 맡긴 경우 질문에 답하면 AI가 참가자 정보를 저장·검증합니다. 수동 설치라면 `config.yaml`의 `attendee:`를 직접 채우세요. `config.yaml`에는 개인정보가 들어가므로 공유하거나 커밋하지 마세요.

## 1. 오늘 타임라인
| 시각(KST) | 할 일 |
|---|---|
| ~16:30 | `python tixr_rush.py --setup` → 열린 Chrome에서 **Tixr 로그인**, Account > Payment Methods 에 **카드 저장 + Use as default**, 이벤트 페이지 열어 DataDome 확인 뜨면 직접 통과 |
| 16:50 | `python tixr_rush.py --dry-run` → 시계 오프셋·페이지 로드·"Build Your Experience / Side Events (Available Soon)" 카드 탐지 확인 |
| 16:58 | 라이브 실행 (아래). VPN/프록시 끄기, 탭은 이 한 개만, 다른 기기에서 같은 계정 로그인 금지 |
| 17:00:00 | 자동으로 새로고침 → 열림 감지 → 담기 → 결제 직전 알람 → **직접 Pay 클릭** |

## 2. 명령
```bash
python tixr_rush.py --setup                 # 로그인/카드 저장용 Chrome 열기
python tixr_rush.py --dry-run               # 지금 검증 (클릭 없음)
python tixr_rush.py --clock-only            # 시계 동기화만 확인

python tixr_rush.py                         # 라이브 (결제 직전에서 정지)  ← 권장
python tixr_rush.py --no-reload             # 라이브, 새로고침은 내가 17:00:00에 F5 (열림 감지·담기만 자동) ← 가장 안전
python tixr_rush.py --auto-pay              # 마지막 결제 버튼까지 자동 클릭 (본인 선택/책임)
python tixr_rush.py --target "+30"          # 지금부터 30초 뒤를 오픈으로 가정 (리허설용)
```
로그/스크린샷: `logs/` (밀리초 타임스탬프).

## 3. 동작 요약
- 시계: time.apple.com SNTP(주) + Tixr 서버 Date 헤더(보조, ±0.5s)로 오프셋 보정 → 17:00:00.000 에 맞춤. 2초 전부터 **최소 1초(기본 2초) 간격**으로만 새로고침.
- 캡차(DataDome)/대기열이 보이면 **자동화 정지 + 소리("captcha"/"queue") + 창 앞으로** → 직접 해결하고 터미널에서 Enter 하면 재개. 캡차 풀이/우회, 숨은 API, 병렬 세션 없음.
- 빌더에서 텍스트(`standard admission`, `main event`, `premium experience`)로 항목을 찾아 담고, 이름/이메일/Riot ID/Play Riftbound 이메일 칸이 보이면 `config.yaml` 값 입력, 약관 체크, Continue/Checkout 진행. 부스터박스 등 다른 추가상품은 "No thanks".
- 20초(`step_timeout`) 진전이 없으면 소리 + 창 앞으로 + **수동 인계**(브라우저는 닫지 않음).
- 오픈 후 실제 문구/UI가 다르면 `config.yaml` 의 `text:` 정규식만 고치면 됩니다. 오픈 직전엔 UI를 못 봤으므로 **첫 실전은 사람이 화면을 같이 보고 있어야** 합니다.

## 4. 수동 병행 팁 (스크립트가 막히면 이것만으로도 빠름)
1. 16:55 이미 로그인 + 카드 default 저장 + 이벤트 페이지 열어둔 한 탭만 유지(쿠키 허용, 확장프로그램/VPN 끄기).
2. 대기열이 뜨면 **새로고침 금지**(Tixr 공식 안내). 순서는 오픈 시점에 무작위 배정.
3. 정각 직후 한 번만 F5 → Build Your Experience → 배지 → Main Event → Premium 순으로. 장바구니 타이머가 뜨면 바로 결제(보유 시간은 제한적, 만료 시 초기화).
4. 이름/Riot ID/이메일을 메모장에 복붙 준비. 카드 인증(3DS) 앱 미리 켜두기.
5. 매진되면 대기자(waitlist)·12/16 17:00 KST 사이드이벤트 판매 확인.

## 5. 위험 (꼭 읽기)
- **Tixr 이용약관**: 자동화 도구(robot/spider/automated tool)로 사이트 사용자 행동을 재현하는 것을 서면 허가 없이는 금지, 24시간 1,500페이지 초과 요청 금지. 또한 Tixr/DataDome는 "반복 새로고침, 다중 탭/기기, VPN, 스크립트 차단 확장"을 봇 신호로 보고 **세션 정지/계정 플래그**를 걸 수 있다고 안내합니다. → 위반 시 주문 취소·계정 차단 가능. 부담되면 `--no-reload` 또는 순수 수동으로.
- 새로고침 간격을 줄이거나 창을 여러 개 띄우지 마세요(오히려 차단·큐 후순위).
- **이름 고정**: 배지는 구매 시 참가자 이름으로 고정, 양도/재판매 불가. 신분증 표기와 동일하게 입력. 대회 참가는 Riot 계정 + Play Riftbound 계정 이메일 필요.
- `--auto-pay` 는 잘못 담긴 구성도 그대로 결제합니다. 처음엔 기본(직전 정지)을 권장.
- 클라우드 박스에서는 DataDome(403)에 막혀 실제 페이지의 셀렉터를 검증하지 못했습니다. 로컬 목업으로 흐름만 검증했습니다.
