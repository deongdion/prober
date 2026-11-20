# jadx 기능 대조 (2026-11-20)

jadx 소스(`jadx-cli`의 `JadxCLIArgs`, `jadx-plugins`의 입력 플러그인, `jadx-core`의 디컴파일 패스)를 기준으로 redex와 항목별로 대조했다.

표기: ✅ 됨(1점), 🟡 일부만 됨(0.5점), ❌ 없음(0점)

**결론:** 항목 수로는 약 44%, 난이도를 반영하면 약 30%다. jadx의 핵심인 "구조가 복원된 Java"는 아직 0%이고, 그쪽이 가장 크고 어려운 부분이다.

## 1. 입력 형식: 8/14 (57%)

| 항목 | 상태 | 비고 |
|---|---|---|
| apk, dex, zip | ✅ | |
| xapk, apkm, apks | ✅ | 분할 APK |
| jar, class | 🟡 | 바이트코드 목록만 낸다. jadx는 Java로 디컴파일한다 |
| aar | 🟡 | 중첩 zip 처리로 읽힐 것으로 보이지만 검증하지 않았다 |
| aab | 🟡 | 코드만 읽는다. 리소스는 proto 형식이라 경고만 낸다 |
| smali | ❌ | |
| arsc 단독 파일 | ❌ | |
| `.jadx.kts` 스크립트, raung | ❌ | |

## 2. 디컴파일 핵심(jadx-core): 9.5/24 (40%), 난이도 가중 약 20%

| 항목 | 상태 |
|---|---|
| dex 파싱, fallback 모드, simple 모드 | ✅ |
| 디버그 정보(변수 이름, 줄 번호) | ✅ |
| 내부 클래스를 바깥 클래스 안에 넣기 | ✅ |
| 제네릭 시그니처, 어노테이션 | ✅ |
| Kotlin 메타데이터 이름 | ✅ |
| CFG·지배자·SSA | ✅ (내부 분석만 함, 출력에는 아직 안 쓰임) |
| override 판단 | 🟡 (이름 짓기에만 씀) |
| **타입 추론** | ❌ |
| **코드 변수 합치기와 이름 짓기** | ❌ |
| **구조 복원(if/loop/switch)** | ❌ |
| **try/catch 영역**, finally 추출 | ❌ |
| switch on string/enum 복원, enum 클래스 복원 | ❌ |
| 익명 클래스·람다 인라인, synthetic 메서드 인라인, Kotlin 람다 인라인 | ❌ |
| 상수 치환(R.id 등), 문자열 연결 복원 | ❌ |
| 필드 초기화 추출, deboxing | ❌ |

## 3. 출력·내보내기: 2/10 (20%)

| 항목 | 상태 | 비고 |
|---|---|---|
| Java 소스 디렉터리 출력 | ✅ | |
| 단일 클래스(`--single-class`) | ✅ | `--class`, 패키지 패턴까지 지원한다 |
| `--single-class-output` | ❌ | |
| 소스·리소스 디렉터리 분리(`-ds`, `-dr`) | ❌ | |
| JSON 코드 출력(`--output-format json`) | ❌ | |
| Gradle 프로젝트 내보내기(`-e`) | ❌ | |
| CFG dot(`--cfg`, `--raw-cfg`), 호출 그래프(`--call-graph`) | ❌ | |
| `--comments-level` | ❌ | |

## 4. 리소스: 4/6 (67%)

| 항목 | 상태 |
|---|---|
| 매니페스트, arsc → `values*/`, 바이너리 XML | ✅ |
| 짧게 줄인 리소스 경로 복원 | ✅ |
| `--no-xml-pretty-print` | ❌ |
| 리소스 이름 deobf, 헤더로 확장자 찾기 | ❌ |

## 5. 이름·난독화 해제: 4.5/12 (38%)

| 항목 | 상태 | 비고 |
|---|---|---|
| `--deobf`, `--deobf-min`, `--deobf-max` | ✅ | |
| Kotlin 이름 끄기 | ✅ | |
| `--mappings-path` | 🟡 | ProGuard/R8 형식만 읽는다. jadx는 Tiny와 Enigma를 읽는다 |
| whitelist, JOBF 설정 파일과 모드 | ❌ | |
| 소스 파일 이름을 클래스 별칭으로 쓰기, repeat-limit | ❌ | |
| Kotlin intrinsics로 변수 이름 짓기 | ❌ | |
| `--mappings-mode`, `--rename-flags` | ❌ | |

## 6. 실행·설정 옵션: 9/16 (56%)

| 항목 | 상태 |
|---|---|
| `-j`, `-q`, `-v`, `--version`, `-h` | ✅ |
| `--no-src`, `--no-res`, `--no-debug-info` | ✅ |
| `--log-level`, `--config`, `--save-config`, `--print-files` | ❌ |
| `--use-dx`, 플러그인(`-P`, `--disable-plugins`) | ❌ |
| `--no-imports`, `--escape-unicode`, `--integer-format` | ❌ |

## 7. GUI·도구: 0/3 (0%)

- jadx-gui, 코드 검색, 디스크 캐시 모두 아직 없다.

## 합계

| 기준 | 비율 |
|---|---|
| 항목 수(85개 중 37점) | **약 44%** |
| 난이도 가중(디컴파일 핵심 50%, GUI 10%, 나머지 40%) | **약 30%** |
| GUI를 빼고 CLI만 비교 | 약 33% |

## jadx에 없는 redex만의 기능

- `--zip` 출력: NTFS에서 훨씬 빠르다.
- `--index`, `--report`: 클래스 목록과 요약을 JSON으로 낸다.
- `--max-class-text`, `--max-method-text`와 입력에 비례하는 예산: 악성 입력을 막는다.
- 더 촘촘한 zip bomb·경로 탈출 방어, 진행률 표시, dex v41 컨테이너 지원

## 다음 순서

남은 비중의 대부분은 로드맵(GUIDE.md 6장) M3~M6, 즉 타입 추론 → 구조 복원 → 정제다. 이게 끝나면 디컴파일 핵심 항목이 대부분 채워지고, 가중 비율도 크게 오른다.
