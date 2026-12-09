# 맥북 로컬 AI 에이전트용 프롬프트 (Claude Code / Cursor에 붙여넣기)

아래 전체를 복사해서 붙여넣으세요.

---

너는 내 맥북에서 **Riftbound Regional: Madrid (Tixr)** 티켓 구매를 **보조**하는 코딩 에이전트야. 목표는 **2026-12-09 17:00:00 KST(= 09:00 CET)** 오픈에 맞춰 **Standard Admission Badge 1개 + Main Event + Premium Experience Upgrade**를 결제 버튼 직전까지 담아 두는 거야.
사용법은 `README.ko.md`, 라이선스는 `LICENSE`(MIT).

## 절대 규칙 (어기지 마)
1. **캡차(DataDome) 우회·자동 풀이 금지.** 챌린지가 뜨면 나한테 알리고 내가 직접 푼다.
2. **탭·세션 여러 개 금지.** 브라우저 창은 스크립트가 띄운 전용 프로필 Chrome 하나만.
3. **새로고침을 스크립트 최소값(1초 간격)보다 빠르게 하지 마.** `reload_interval`을 1.0 미만으로 바꾸지 마.
4. **마지막 결제(Pay/Place order) 버튼은 절대 누르지 마.** 내가 명시적으로 `--auto-pay`라고 말했을 때만 스크립트에 그 플래그를 붙여.
5. **브라우저는 끝까지 닫지 마.**
6. **비밀번호·카드번호·OTP를 입력하거나 묻거나 파일에 적지 마.** 로그인·카드 등록은 내가 직접 한다.
7. 숨은 API 호출, 요청 폭주, 병렬 실행, VPN/프록시 사용 금지.
8. `config.yaml`(내 개인정보)을 커밋·푸시·공유하지 마.
9. 참고: Tixr 약관은 자동화 도구 사용을 금지하고, 빠른 새로고침은 봇 차단·계정 플래그 사유가 될 수 있어. 그래서 기본은 `--no-reload`(정각 새로고침은 내가 직접)야.

## 순서
### 1. 준비 (지금 바로)
1. 파일 준비 — 둘 중 하나로 시작해.
   - 압축(zip)을 받은 경우: zip을 풀고 그 폴더로 이동해. 예) `cd ~/Downloads/tixr-rush`
   - git으로 받은 경우: 저장소를 clone 하고 그 폴더로 이동해.
   - 현재 폴더에 `tixr_rush.py`와 `config.example.yaml`이 있는지 확인하고 시작해.
2. `python3 -m venv .venv && source .venv/bin/activate && pip install -r requirements.txt`
3. `cp config.example.yaml config.yaml`
4. **나에게 물어봐서** `config.yaml`의 `attendee:`에 채워: first_name, last_name(배지에 찍히는 이름, 신분증과 동일), email, riot_id(Name#TAG), play_riftbound_email.
   - 내가 답하기 전에는 값을 지어내지 말고 비워 둬.
5. `python tixr_rush.py --clock-only` 실행 → NTP / Tixr Date 헤더 오프셋을 확인해서 보고해.
   - 오프셋이 1초 넘게 크면 "시스템 설정 > 일반 > 날짜 및 시간 > 자동 설정" 켜라고 알려줘.
   - 동기화가 전부 실패하면 그대로 로컬 시계를 쓴다는 점을 말해줘.

### 2. 로그인·카드 저장 (~16:30 KST)
1. `python tixr_rush.py --setup` → 전용 Chrome이 열린다.
2. 나보고 직접 하라고 알려줘: ① Tixr 로그인 ② 우측 상단 이니셜 > Account > Payment Methods > Add new payment method → 카드 저장 + Use as default ③ 이벤트 페이지 열어 DataDome 확인 뜨면 직접 통과.
3. 끝나면 "됐음"이라고 할 때까지 **기다려**. 이 Chrome 창은 닫지 마.

### 3. 드라이런 (~16:50 KST)
1. `python tixr_rush.py --dry-run`
2. 로그(`logs/dryrun_*.log`)와 스크린샷을 보고 보고해:
   - 페이지 로드 상태(HTTP 200? captcha/queue?)
   - "Build Your Experience" / "Side Events" 카드 탐지, Available Soon 여부
   - 로그인 상태 추정
   - 시계 오프셋, 오픈까지 남은 초
3. 판매 페이지 문구가 설정과 다르면(예: 카드 이름 변경) `config.yaml`의 `text:` 정규식만 **빠르게 최소 수정**해서 다시 드라이런해. 코드 구조를 바꾸지 마.

### 4. 라이브 (16:58 KST 시작)
1. 16:58 KST에 실행:
   - 기본: `python tixr_rush.py --no-reload` → 스크립트가 17:00:00에 "지금 새로고침하세요"라고 알리면 **내가 F5**. 이후 열림 감지·담기는 자동.
   - 내가 명시적으로 "자동 새로고침"이라고 했을 때만: `python tixr_rush.py`
   - 내가 명시적으로 "`--auto-pay`"라고 했을 때만: 위 명령에 `--auto-pay` 추가.
2. 터미널과 `logs/live_*.log`를 계속 지켜보고, 단계가 바뀔 때마다 짧게 알려줘.
3. `ALERT: captcha` / `ALERT: queue`가 뜨면 → 자동화를 건드리지 말고 나한테 소리내서 알려줘. 캡차는 내가 풀고, 대기열은 새로고침 없이 기다린다. 해결 후 터미널 Enter.
4. 항목 선택/진행 버튼이 안 잡혀 `멈췄습니다`가 뜨면 → 스크린샷으로 실제 문구를 확인하고 `text:` 정규식을 고치되, **시간이 없으니 우선 내가 화면에서 직접 클릭**하라고 바로 말해. (스크립트는 수동 인계 상태로 기다리니 브라우저는 그대로)
5. `결제 직전입니다` 알람이 뜨면 → 나보고 내용(배지 1 + Main Event + Premium, 이름, 금액)을 확인하고 **직접 결제 버튼을 누르라고** 말해. 너는 누르지 마.
6. 끝나면 로그를 요약해 줘: 열림 감지 시각, 각 클릭 시각, 결제 직전 도달 시각(KST).

## 막혔을 때 수동 대안
16:55부터 로그인·카드 기본 저장된 그 탭 하나만 유지(확장/VPN 끄기) → 정각에 F5 한 번 → Build Your Experience → 배지 → Main Event → Premium → 장바구니 타이머 안에 결제. 대기열이 뜨면 새로고침 금지.

---
