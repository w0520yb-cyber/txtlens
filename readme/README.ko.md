<p align="center">
  <img src="../packaging/windows/txtlens-icon-1024.png" width="128" alt="TxtLens 아이콘">
</p>

<h1 align="center">TxtLens</h1>

<p align="center"><b>메모장처럼 단순하게 — 하지만 거대한 파일도 순식간에 열리고, 검색과 편집이 됩니다.</b></p>

<p align="center">
  <a href="../README.md">English</a> |
  <a href="./README.zh-CN.md">简体中文</a> |
  <a href="./README.zh-TW.md">繁體中文</a> |
  <a href="./README.ja.md">日本語</a> |
  <b>한국어</b> |
  <a href="./README.es.md">Español</a> |
  <a href="./README.fr.md">Français</a> |
  <a href="./README.de.md">Deutsch</a> |
  <a href="./README.pt.md">Português</a> |
  <a href="./README.ru.md">Русский</a>
</p>

<p align="center">
  <a href="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml"><img src="https://github.com/w0520yb-cyber/txtlens/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="../LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-lightgrey.svg" alt="플랫폼: Windows | macOS | Linux">
  <img src="https://img.shields.io/badge/Rust-stable-orange.svg" alt="Rust stable">
</p>

## 다운로드

| 플랫폼 | 다운로드 |
|---|---|
| **Windows** (설치 프로그램, 사용자 단위, 관리자 권한 불필요) | **[TxtLens-Setup-0.5.6.exe](https://tool.hiwenhua.cn/bigpad/TxtLens-Setup-0.5.6.exe)** |
| 모든 플랫폼 / 다른 버전 | [GitHub Releases](https://github.com/w0520yb-cyber/txtlens/releases) |

> Windows 설치 프로그램은 아직 코드 서명이 없어 첫 실행 시 SmartScreen
> 경고가 뜰 수 있습니다. **추가 정보 → 실행**을 선택하세요. macOS 빌드는
> 아직 공증되지 않았으니 처음에는 우클릭 후 **열기**를 선택하세요.

## 왜 TxtLens인가요?

Windows 메모장은 수백 MB짜리 로그를 열면 그대로 멈춰 버립니다. 분할 뷰어는
파일을 열 수는 있지만 조각조각 잘라 놓아 읽기 어렵고, 하나의 문서로 편집할
수도 없습니다. 본격적인 편집기는 파일 전체를 메모리에 올려 느려집니다.

TxtLens는 분할을 내부에 숨깁니다. 파일은 불러오지 않고 메모리 매핑하며,
화면에 보이는 줄만 그리고, 편집은 피스 테이블로 처리합니다. 2 KB든 2 GB든
열리는 것은 하나의 연속된, 편집 가능한 문서입니다.

## 기능

- **거대한 파일이 순식간에 열림** — `mmap` + 성긴 줄 인덱스(1024줄마다
  체크포인트 1개). "열기 방식" 대화상자도, 읽기 전용 잠금도 없습니다.
- **가상 스크롤** — 보이는 줄만 배치하고 그리므로 백만 줄 로그도 부드럽게
  스크롤됩니다.
- **완전한 편집** — 피스 테이블 편집, 실행 취소/다시 실행, 선택과
  클립보드, CJK IME 조합, 원자적 저장(임시 파일 + 이름 변경, Windows에서는
  매핑을 먼저 해제).
- **인코딩 인식** — UTF-8, UTF-16LE/BE, GB18030(GBK 포함)을 자동 감지하고,
  변환 없이 원래 인코딩 그대로 저장합니다. 다른 편집기에서 깨지는 중국어
  다른 이름으로 저장하면 UTF-8, GB18030, UTF-16LE로 변환도 가능합니다.
  다른 편집기에서 깨지는 중국어 텍스트 파일을 위해 만들었습니다.
- **빠른 찾기** — `Ctrl+F` 팝업, 진행률과 취소가 있는 백그라운드 바이트
  단위 검색, 일치 항목 강조와 k/N 이동.
- **다중 탭** — 파일을 열면 현재 탭을 교체하지 않고 새 탭이 열립니다.
  같은 파일 중복 방지, 저장 안 됨 표시 점, 닫기 확인,
  `Ctrl+W` / `Ctrl+Tab` / `Ctrl+1..9`, 다른 이름으로 저장 가능한 새 탭.
- **구문 강조** — SQL, JSON, XML, YAML, Rust, Python 6개 언어의
  키워드/문자열/숫자/주석 색상 표시(보이는 줄만 검사).
- **Markdown 편집/분할/미리보기** — `.md` 파일은 자동으로 렌더링
  미리보기로 열리며, 탭 바 오른쪽에서 편집/분할(실시간 미리보기, 스크롤
  동기화)/미리보기 세 모드를 전환할 수 있습니다(`Ctrl+Shift+V` 순환).
  제목, 목록, 인용, 코드 블록, 표, 링크 지원. 너무 큰 파일은 편집 모드에
  머뭅니다.
- **Apple 스타일의 깔끔한 UI** — 가는 구분선, 캡슐형 탭, 카드형 대화상자,
  시스템을 따르는 다크 모드, 열기/새로 만들기 진입점이 있는 빈 상태 페이지.
  데모 데이터도 잡동사니도 없습니다.
- **Windows 통합** — 25가지 텍스트 확장자의 "연결 프로그램"에 등록되지만
  기본 프로그램은 빼앗지 않습니다. 앱 내 업데이트 확인은 버전과 릴리스
  노트를 보여주고 설치 프로그램을 내려받습니다(몰래 설치하지 않습니다).
- **크로스 플랫폼** — 하나의 Rust 코드베이스: Windows는 GPUI 정식판,
  macOS는 GPUI 실험판, Linux는 현재 egui판입니다.

의도적인 비목표: 플러그인, 프로젝트 트리, 설정 센터, 클라우드
동기화. 단순함 자체가 목적입니다.

## 성능

동봉된 벤치마크 스크립트로 측정(release 빌드, 웜 캐시, Linux VM,
2026-12-24. 방법과 전체 표는 [docs/BENCHMARKS.md](../docs/BENCHMARKS.md)):

| 샘플 | 작업 | 중앙값 |
|---|---|---:|
| 200 MiB UTF-8 로그, 1,969,942줄 | 열기 + 줄 인덱스 구축 (`info`) | **89.7 ms** |
| 200 MiB UTF-8 로그 | `ERROR` 전체 텍스트 검색 | **77.3 ms** |

직접 재현해 보세요:

```bash
python3 scripts/gen_big_log.py --size-mb 200 --out samples/big.log
python3 scripts/bench.py samples/big.log
```

`gen_big_log.py`는 재현 가능한 로그 샘플(UTF-8/GBK, ERROR 줄, 중국어 줄,
초장문 줄)을 스트리밍 생성하고, `bench.py`는 CLI의 `info`와 `search`를
측정합니다.

## 스크린샷

![TxtLens — huge log with find popup](../docs/assets/screenshot-log.png)

![TxtLens — Markdown preview](../docs/assets/screenshot-markdown.png)

![TxtLens — empty state](../docs/assets/screenshot-empty.png)

## 키보드 단축키

| 단축키 | 동작 |
|---|---|
| `Ctrl+O` | 파일 열기 |
| `Ctrl+N` | 새 탭 |
| `Ctrl+S` | 저장 |
| `Ctrl+W` | 탭 닫기 |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | 다음 / 이전 탭 |
| `Ctrl+1..9` | 탭으로 이동 |
| `Ctrl+F` | 찾기 (Enter = 다음, Shift+Enter = 이전, Esc = 닫기) |
| `Ctrl+Z` / `Ctrl+Y` | 실행 취소 / 다시 실행 |
| `Ctrl+A` / `Ctrl+C` / `Ctrl+X` / `Ctrl+V` | 전체 선택 / 복사 / 잘라내기 / 붙여넣기 |
| `Ctrl+Shift+V` | Markdown 미리보기 전환 |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | 확대 / 축소 / 초기화 |

macOS에서는 `Ctrl` 대신 `Cmd`를 사용합니다.

## 소스에서 빌드

Rust stable이 필요합니다:

```bash
cargo build --release -p txtlens-app
cargo test --workspace
```

Linux 빌드에는 eframe/winit 시스템 라이브러리와 OpenSSL(업데이트 확인에
시스템 네이티브 TLS 사용)이 필요합니다.
[docs/PACKAGING.md](../docs/PACKAGING.md)를 참고하세요. Windows 설치
프로그램은 Inno Setup 6으로 `packaging/windows/txtlens.iss`에서 빌드합니다.

## 아키텍처

```
crates/
  txtlens-core/   # mmap 문서, 인코딩 감지, 성긴 줄 인덱스,
                  # 피스 테이블 편집, 바이트 단위 검색 — 플랫폼 코드 없음
  txtlens-app/    # egui/eframe GUI: 가상 스크롤, 탭, 찾기 팝업,
                  # Markdown 미리보기, 업데이트 확인
```

코어 크레이트는 큰 파일을 `String`/`Vec`로 통째로 읽는 일이 절대 없습니다.
위치는 모두 원래 인코딩 기준 바이트 오프셋입니다. 플랫폼 차이(글꼴,
대화상자, 패키징, 파일 연결, Ctrl/Cmd 대응)는 얇은 앱 레이어에 있습니다.

## 로드맵

- [ ] 렌더링을 GPUI(네이티브 DirectWrite/CoreText 텍스트)로 이전해 글꼴을
      더 선명하게 — 프로토타입 검증 완료
- [ ] 빈 상태 페이지에 최근 파일
- [ ] 설정 유지(테마, 글꼴 크기, 줄 번호)
- [ ] 수백만 문자 단일 줄의 분할 렌더링
- [ ] Windows 설치 프로그램 서명 / macOS 공증

## 기여하기

이슈와 풀 리퀘스트를 환영합니다. 범위는 좁게 유지해 주세요 — TxtLens는
메모장이지 IDE가 아닙니다. 제출 전에 `cargo test --workspace`,
`cargo clippy --workspace -- -D warnings`, `cargo fmt --all`을 실행하세요.
벤치마크 수치는 머신, 샘플, 캐시 상태를 함께 적어 주세요
([docs/BENCHMARKS.md](../docs/BENCHMARKS.md) 참고).

## 라이선스

[MIT](../LICENSE) © TxtLens Contributors
