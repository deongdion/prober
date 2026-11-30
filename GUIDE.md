# redex 지침서

jadx(Dex → Java 디컴파일러)를 Rust로 다시 만드는 개인용 도구 **redex**의 설계·작업 지침서.
jadx의 무엇이 문제이고, redex에서 그 문제를 **어디서 어떻게** 해결할지 정리한다.

- 분석 기준: `skylot/jadx` master `5377e1e` (2026-11-17), 로컬 사본 `C:\Users\user\Desktop\2026-11-23\redex-ref\jadx`
- 경로 약어: `core/` = `jadx-core/src/main/java/jadx/core/`, `V/` = `core/dex/visitors/`
- 근거는 전부 코드 읽기 결과다. 실제 실행·측정한 수치는 아직 없다.
- **이 문서의 문제점·해결책·효과는 모두 가설이다.** 실측으로 확인되기 전에는 사실로 취급하지 않는다(0.2).

---

## 0. 원칙

0. **실측만 신뢰한다.** 개선은 측정된 결과로만 인정한다. 추론, 설계 의도, 논문 주장, 코드 읽기 결과는 가설일 뿐이다. 자세한 규칙은 0.2.
1. **코드를 잃지 않는다.** 복원이 실패하면 덜 예쁜 형태(라벨 블록 → 디스패처 루프)로 내려가되, 원본 CFG의 모든 블록·엣지가 출력에 반영돼야 한다. jadx처럼 "경고만 남기고 코드 삭제"는 금지.
2. **조용히 틀리지 않는다.** 타입·캐스트·오버로드는 검증기로 확인한다. 확신할 수 없으면 명시적 캐스트를 남긴다.
3. **메모리는 상한이 있다.** 메서드 IR은 처리 후 즉시 버린다. 전역 상태는 단계가 끝나면 읽기 전용이 된다.
4. **결정적이다.** 같은 입력·옵션이면 스레드 수와 무관하게 같은 출력.
5. **jadx 테스트가 스펙이다.** jadx 통합 테스트를 코퍼스로 수확해 정답지로 쓴다.
6. **코딩 규칙은 아래 0.1을 따른다.** 이 문서와 사용자 대화만 한국어.

### 0.1 코딩 규칙 (필수)

**코드 안의 글자는 전부 영어**
- 대상: 에러, 로그, UI 문구, MCP 응답, 주석, 식별자, 커밋 메시지.
- 한국어는 이 문서와 사용자 대화에만 쓴다.

**코드에는 브랜드가 없다**
- 제품 이름과 id(앱 이름, 바이너리 표시 이름, MCP 서버 이름, 캐시 디렉터리 이름, User-Agent 등)는 `brand/brand.toml`에만 둔다.
- 값은 빌드 때 `engine/build.rs`가 `brand/brand.toml`을 읽어 생성하고, 코드는 `engine::brand` 상수(`engine::brand::NAME`, `engine::brand::ID` 등)로만 읽는다.
- crate, 모듈, 타입, 변수 이름은 흔한 관례 이름을 쓴다: `engine`, `cli`, `mcp`, `app`, `Program`, `Decompiler`. 브랜드 접두사(`redex-*`, `RedexFoo`)는 금지다.
- 폴더 이름 `redex/`와 이 문서 제목은 코드가 아니라서 예외다.

**에러는 타입으로, 문장은 앞단에서**
- `engine`은 `engine::Error`(`thiserror` enum)와 `engine::Result<T>`만 돌려준다.
- variant에는 구조화된 데이터를 담는다(예: `Error::InvalidDex { offset: u32, kind: DexErrorKind }`).
- `#[error("...")]`는 짧은 영어 기술 요약만 쓴다. 사람이 읽는 안내 문장이 아니다.
- **사람이 읽는 문장은 앱 UI 층(`cli`, 이후 `gui`)과 MCP 응답 층(`mcp`)에서만 만든다.** 그 층은 `anyhow`를 써도 된다.
- `engine`에서는 `anyhow!`, `bail!("문장")`, 문자열 에러, `panic!`/`unwrap()`을 금지한다(테스트 제외).
- 새 실패 종류가 생기면 enum variant를 추가한다.
- 메서드 단위 디컴파일 경고·폴백도 문자열 주석이 아니라 `engine::diag::Diagnostic` enum으로 남긴다. 출력 코드에 넣을 주석 문구는 `engine::codegen`의 고정 템플릿 한 곳에서만 만든다.

---

**플랫폼: Windows와 macOS 모두 지원 (필수)**
- 대상: Windows x86_64, macOS aarch64(Apple Silicon)와 x86_64(Intel). Linux는 덤으로 컴파일만 유지한다.
- `engine`은 플랫폼 독립 crate만 쓴다. OS별 코드는 `#[cfg]`로 분리하고 양쪽을 다 구현한다.
- 변경마다 `cargo check --target aarch64-apple-darwin`과 `--target x86_64-apple-darwin`이 통과해야 한다(Windows에서 크로스 검사). 실제 맥 실행 검증은 맥 기기나 macOS CI에서 한다.
- 출력 경로는 대소문자를 구분하지 않는 파일시스템(Windows NTFS, macOS APFS 기본값)을 전제로 충돌을 피한다.
- 측정 스크립트는 POSIX sh로 작성하고 Windows 전용 도구(`cygpath`, `.exe`)는 감지해서 쓴다.

### 0.2 실측 규칙 (필수)

**상태 표시**
- 이 문서의 모든 주장(jadx 문제점, redex 해결책, 효과)에 상태를 붙인다.
  - `가설`: 코드 읽기나 설계상 예상. **기본값.**
  - `재현됨`: jadx에서 실제로 재현했다(테스트 입력과 출력 보관).
  - `실측`: redex에서 측정해 개선이 확인됐다(결과 파일 링크).
  - `기각`: 측정 결과 효과가 없거나 나빠졌다. 지우지 않고 남긴다.
- jadx 문제점(2장)은 **재현 테스트를 만들어 `재현됨`이 되기 전에는 고칠 대상으로 삼지 않는다.**

**변경 채택 기준**
- 성능·품질에 영향을 주는 모든 변경은 **같은 입력, 같은 환경에서 변경 전후를 측정**한다. 수치가 나아졌을 때만 병합한다.
- 나빠진 지표가 하나라도 있으면 원인을 기록하고, 사용자 결정 없이는 병합하지 않는다.
- "빨라질 것이다", "더 정확할 것이다"는 채택 근거가 아니다. 근거는 결과 파일의 숫자뿐이다.

**측정 방법**
- **기준선**: 같은 입력으로 jadx(고정 버전, 로컬 사본 `5377e1e`를 빌드한 것)를 먼저 측정해 저장한다. redex의 모든 수치는 이 기준선과 비교한다.
- **입력 세트**: 코퍼스(4.1)와 실APK 세트(4.4). 크기별로 소·중·대형을 고정해 두고 바꾸지 않는다. 바꿀 때는 기준선부터 다시 잰다.
- **환경 고정**: 같은 머신, 전원 모드 고정, 다른 무거운 프로세스 종료. 기기 사양과 OS 버전, 커밋 해시를 결과에 함께 기록한다.
- **반복**: 성능 지표는 워밍업 1회 후 최소 5회 측정해 중앙값과 최소·최대를 기록한다. 차이가 측정 편차보다 작으면 "차이 없음"으로 판정한다.
- **결과 저장**: `bench/results/<date>-<commit>-<name>.json`으로 커밋한다. 원본 로그도 같이 남긴다. 결과가 없는 개선 주장은 문서에 쓰지 않는다.

**지표**

| 영역 | 지표 | 측정 도구 |
|---|---|---|
| 성능 | 최대 RSS, 전체 시간, CPU 시간, 로드 시간, 첫 검색 시간, 재오픈 시간 | 프로세스 외부 측정 (Windows: 작업 개체 기반 래퍼 / `hyperfine`) |
| 범위 | 완전 구조화 메서드 비율, 폴백 단계별 메서드 수, 코드 손실 0 여부(검증기) | `engine::diag` JSON 리포트 |
| 정확성 | 단언 통과율(A), 스냅샷 차이(B), 재컴파일·`check()` 실행 통과율(C), 클래스별 `javac` 컴파일 성공률 | 4.2 러너 |
| 가독성 | 기계적 이름 비율, 근거별 이름 분포, 이름 변경 후 컴파일 성공률 | 리네임 매핑 파일 집계 |

**보고**
- 사용자에게는 측정한 숫자와 비교 대상만 보고한다. 측정하지 않은 것은 "미측정"이라고 쓴다.

### 0.3 저장소 · 푸시 규칙

- 원격 저장소: `https://github.com/deongdion/redex` (비공개). 커밋 작성자는 `deongdion`이며, 커밋 메시지에 도구 표시를 넣지 않는다.
- **개선이 실측으로 확인된 버전만 푸시한다.** 로컬 커밋은 자유롭게 하되, 원격 `main`에 올리는 조건은 다음과 같다.
  1. 이전에 푸시한 버전(첫 푸시는 jadx 기준선) 대비, 0.2 지표 중 하나 이상이 `bench compare`에서 `better`다.
  2. 나머지 지표에 `worse`가 없다(정확성 지표는 한 개라도 나빠지면 안 된다).
  3. 근거 결과 파일(`bench/results/*.json`)이 같은 커밋에 들어 있다.
- 푸시할 때 커밋 메시지나 태그에 비교 대상과 핵심 수치를 적는다.
- **에이전트 리뷰 게이트 (필수)**: 위 조건을 채운 뒤에도 바로 푸시하지 않는다.
  1. 독립된 리뷰 에이전트들에게 변경분(코드 + 측정 결과 + 출력 샘플)을 검토받는다. 리뷰어에게는 결론을 주지 않고 코드와 데이터만 준다.
  2. 지적된 문제를 모두 고치거나, 고치지 않는 이유를 근거와 함께 기록한다.
  3. 고친 결과를 다시 측정하고 다시 리뷰받는다. 지적이 남지 않을 때까지 반복한다.
  4. 마지막 리뷰에서 **최종 승인**을 받은 경우에만 푸시한다. 리뷰 기록은 `reviews/<date>-<commit>.md`로 같은 커밋에 남긴다.

## 1. jadx 구조 요약

```
입력 플러그인 (dex/java/smali/apk/aab…)
  → RootNode 로드: 전 클래스·메서드 노드 생성
  → 사전 단계 (단일 스레드, 전 클래스): rename/deobf, UsageInfo, 상수 수집, 익명·인라인 후보
  → 클래스별 (스레드 풀, 의존성 배치):
       명령어 IR → 블록/CFG → SSA → 타입 추론 → 단순화
       → 리전(구조 복원) → 후처리 → 코드 생성 → unload
```

- 규모: main Java 약 1,264파일. `jadx-core` 7.8만 줄, `jadx-gui` 5.7만 줄, plugins 1.4만 줄.
- 패스 목록: `core/Jadx.java:102-218`. 약 60개 Visitor가 IR을 제자리에서(in-place) 고친다.
- 오픈 이슈 427개 중 bug 238개, Core 217개. 제목 키워드는 type 32, loop 30, switch 23, try/catch 26.

---

## 2. 문제점 목록 (근거 포함)

> 상태: 아래 항목은 전부 `가설`(코드 읽기)이다. 재현 테스트가 생기면 항목 옆에 `재현됨`과 테스트 경로를 적는다.

### 2.1 입력 · IR

| # | 문제 | 근거 |
|---|---|---|
| I1 | DEX를 통째로 `byte[]`로 힙에 올린다. mmap을 쓰지 않는다. | `DexFileLoader.java:66-91` |
| I2 | 문자열 풀을 캐시하지 않아 매번 MUTF-8로 디코딩한다. `ArgType.object`도 매번 새로 만든다. | `SectionReader.java:173`, `ArgType.java:92` |
| I3 | IR이 포인터 순환 그래프다(Class↔Method, Insn↔Arg↔SSAVar, Block↔Block). 역참조를 손으로 동기화하고, 끊긴 링크가 흔한 버그 유형이다. | `InsnNode.java:55-62`, `SSAVar.java:34-44` |
| I4 | `InsnNode[]`를 코드 유닛 수 크기로 잡아 배열이 희소하다. SSA 버전을 매길 때마다 변수 전체를 훑어 O(n²)이다. | `InsnDecoder.java:45`, `MethodNode.java:588` |
| I5 | 속성 저장소에서 읽기에 동기화가 없어 데이터 레이스가 있다. `InfoStorage`도 잠금 없이 읽는다. | `AttributeStorage.java:98-151`, `InfoStorage.java:20-69` |
| I6 | 전역 static 상태가 있다(`dexUniqId`, `DECOMPILE_WITH_MODE_SYNC`, `EntryConfig` 카운터). | `DexFileLoader.java:33`, `ClassNode.java:310`, `EntryConfig.java:502` |

### 2.2 메모리 · 시간 · 검색

| # | 문제 | 근거 |
|---|---|---|
| P1 | **의존 클래스를 다시 처리한 뒤 해제하지 않는다 (버그로 보임).** 이미 `GENERATED_AND_UNLOADED`인 클래스도 `NOT_LOADED`로 되돌려 전체를 재처리한 뒤 해제하지 않는다. 많이 참조되는 클래스(R, 유틸, 베이스 클래스)가 IR 전체를 든 채 메모리에 남고, 시간도 중복으로 든다. | `ProcessClass.java:48, 64-66, 118-126` |
| P2 | GUI·라이브러리 기본값이 `InMemoryCodeCache`라서 모든 클래스의 코드 문자열과 메타데이터를 RAM에 둔다. | `JadxArgs.java:67`, `InMemoryCodeCache.java:15` |
| P3 | `MethodInlineAttr`, `FieldInitInsnAttr` 같은 Pinned 속성이 다른 클래스의 IR을 unload 뒤에도 붙잡는다. 에러 속성은 Throwable 전체를 보관한다. | `AttributeStorage.java:153`, `JadxError.java:11` |
| P4 | 사전 단계가 단일 스레드로 전 클래스를 순회한다. | `RootNode.java:371-391` |
| P5 | 비싼 알고리즘이 있다. 캐시 없는 `isPathExists` DFS를 중첩 루프에서 호출해 O(n²~n³)이고, `canInsertBreak`는 메서드 시작부터 경로 전체를 훑는다("very expensive"). | `LoopRegionMaker.java:620-641`, `RegionUtils.java:541` |
| P6 | 실패하면 다시 돌린다. finally 추출이 실패하면 파이프라인을 처음부터 재실행하고, 코드 생성 실패 시에도 재시작한다. | `MarkFinallyVisitor.java:472-478`, `CodeGen.java:42-58` |
| P7 | **검색 인덱스가 없다.** 코드 검색은 클래스마다 즉석에서 디컴파일한 뒤 문자열에 `indexOf`나 정규식을 돌린다. 그래서 첫 검색이 곧 앱 전체 디컴파일이고, 결과가 캐시에 쌓여 RAM이 는다. | `jadx-gui/.../search/providers/CodeSearchProvider.java:55-68, 105-117` |
| P8 | 재귀가 깊다. 재귀 DFS와 상호 재귀 RegionMaker 때문에 `StackOverflowError`를 18곳에서 catch한다. | `FixMultiEntryLoops.java:107`, `BlockUtils.java:728` |

### 2.3 CFG · 예외

| # | 문제 | 근거 |
|---|---|---|
| C1 | 예외 흐름을 명령어 단위로 모델링하지 않는다. try 앞뒤에 top/bottom "splitter" 블록을 두고 거기서 핸들러로 잇는다. 그래서 try 중간에서 던지는 경우의 데이터 흐름이 틀어진다. | `BlockExceptionHandler.java:328-511` |
| C2 | CFG를 의미가 아니라 리전 모양을 맞추려고 고친다. 합성 블록이 19곳이고, 블록 복제와 최대 max(100,n)회 반복하는 수정 루프가 있다. | `BlockProcessor.java:66-78, 352-369, 677-773` |
| C3 | 다중 진입 루프(비환원 CFG)는 두 패턴만 처리하고, 나머지는 "Unsupported multi-entry loop pattern"으로 끝난다. | `FixMultiEntryLoops.java:50` |
| C4 | 지배자·클린 후속 블록 같은 캐시 값을 손으로 갱신한다. `updateCleanSuccessors` 호출이 곳곳에 흩어져 있다. | `BlockNode.java:140-163` |

### 2.4 SSA · 변수

| # | 문제 | 근거 |
|---|---|---|
| S1 | out-of-SSA 단계가 없다. phi로 연결된 SSA 변수를 무조건 하나의 Java 변수(`CodeVar`)로 합쳐 타입을 하나로 강제하고, 이것이 타입 충돌의 주원인이다. | `InitCodeVariables.java:90-104` |
| S2 | 예외 핸들러 phi가 부정확하다. `fixLastAssignInTry`로 땜질하고, 원인이 핸들러 연결 오류인 "Not initialized variable"이 나온다. | `SSATransform.java:156-161, 195-234` |

### 2.5 타입 추론 · 캐스트 (조용히 틀리는 영역)

| # | 문제 | 근거 |
|---|---|---|
| T1 | SSA 변수당 타입이 하나뿐이고, 사용 지점에 필요한 변환(widening, boxing, 오버로드 구분)을 기록할 곳이 없다. 캐스트는 나중 패스가 문법 수준에서 다시 붙인다. | `V/typeinference/*` |
| T2 | 비교자가 전순서가 아니라서(CONFLICT=-2) 최선 타입 선택이 바운드 삽입 순서에 따라 달라진다. 제네릭 비교는 변성을 무시한다. | `TypeCompare.java:200-218, 371-383` |
| T3 | 캐스트를 제거할 때 맥락을 보지 않는다. "좁히기가 아니면 제거"라서, 오버로드 선택이나 제네릭에 필요한 캐스트까지 사라진다(PR #3015, #3016). | `ModVisitor.java:407-433`, `SimplifyVisitor.java:218-247`, `ArgType.java:664` |
| T4 | 오버로드 해석이 JLS가 아니라 필터 휴리스틱이다. boxing·varargs 단계가 없다. | `MethodInvokeVisitor.java:102-340` |
| T5 | 문자열 연결 변환 시 `append` 오버로드를 무시한다. 가설: `sb.append((int)c)`가 `"" + c`로 바뀌어 문자가 출력될 수 있다(미검증). | `SimplifyVisitor.java:533-542` |
| T6 | 실패 대응으로 10단계 땜질 체인을 돈다. 브루트포스 탐색은 최대 100만 회이고 변수가 5000개를 넘으면 건너뛴다. 결국 UNKNOWN 타입에 경고 주석을 달고 계속 진행한다. | `FixTypesVisitor.java:74-101`, `TypeSearch.java:36-168` |
| T7 | 추론 뒤에도 타입을 바꾸는 패스(Deboxing, ConstInline, applyFieldType 강제 설정)가 재검증 없이 돈다. | `DeboxingVisitor.java:95-110`, `FixTypesVisitor.java:367` |

### 2.6 구조 복원 (오픈 버그의 중심)

| # | 문제 | 근거 |
|---|---|---|
| R1 | 알고리즘이 지배 경계 기반의 탐욕적 휴리스틱이다. 'out' 블록을 추측하고, 블록 플래그(`ADDED_TO_REGION`, `REMOVE` 등)를 전역에서 고친다. | `RegionMaker.java:52-134`, `RegionStack.java` |
| R2 | **라벨 break가 틀린다.** 출구가 루프 안이면 라벨을 달지 않고, 라벨을 달 때도 항상 가장 바깥 루프에 단다. 중간 루프로 빠져나가는 break가 엉뚱한 루프를 탈출한다(PR #3046). | `LoopRegionMaker.java:712-737` |
| R3 | 메서드 앞쪽 경로에 switch가 하나라도 있으면 break를 넣지 않는다(PR #3041). | `LoopRegionMaker.java:620-641` |
| R4 | `allSameReturns`가 다른 return 블록을 메서드 전체에서 REMOVE로 표시한다. 연속된 switch가 return을 공유하면 코드가 사라진다(#2882, PR #3073). | `SwitchRegionMaker.java:229-279` |
| R5 | try 영역을 사후에 형제 리전으로 감싼다. try 안에서 던진 예외를 자기 핸들러가 잡으면 try 경계가 틀어지고, try 뒤 코드가 사라지거나 위치가 바뀐다(#2627, PR #3068). 핸들러 후속 코드를 메서드 끝에 붙여 순서가 바뀌기도 한다. | `ProcessTryCatchRegions.java:57-118`, `ExcHandlersRegionMaker.java:86-117` |
| R6 | 비환원 순환은 직선 코드처럼 순회한다. 중복을 허용하다가 `regionsLimit`나 `REGIONS_STACK_LIMIT=1000`에 걸려 overflow로 끝난다(PR #3081). | `RegionMaker.java:45-71`, `RegionStack.java:22,66` |
| R7 | **코드가 조용히 사라진다.** `CheckRegions`는 경고만 하고, `ADDED_TO_REGION` 등의 플래그가 붙은 블록은 확인조차 하지 않는다. | `CheckRegions.java:60-71` |
| R8 | 중간 단계 폴백이 없다. AUTO 모드는 실패하면 곧바로 원시 덤프와 `throw UnsupportedOperationException`으로 간다("TODO: try simple mode first"). | `MethodGen.java:264-271, 359-374` |
| R9 | finally 추출이 전부 아니면 전무다. 상태 머신 클래스가 약 20개이고, 실패 시 파이프라인을 재실행한다. NotYetImplemented 테스트 중 5개가 finally 관련이다. | `MarkFinallyVisitor.java:215-303, 472` |
| R10 | 조건 병합(&&, ||, 삼항)이 경로 비교 휴리스틱이다. "Unexpected merge pattern" 예외를 던지고, `AdjustForIfMergeVisitor`는 꺼져 있다. | `IfRegionMaker.java:398-577`, `Jadx.java:159` |

관련 이슈: #2884, #2882, #2770 (switch over string / packed switch), #2656, #2324 (switch out 블록), #2627, #2445, #2357, #2033, #1317, #1248, #1299, #1543 (try/catch/finally), #1442, #1380 (multi-entry loop), #1262, #1295, #1318 (code-duplication), #224 (illegal opcode), #2039 (jsr).

### 2.7 단순화 · 코드 생성 · 이름

| # | 문제 | 근거 |
|---|---|---|
| G1 | 코드 생성이 IR을 고친다(변수 이름 설정, 재시작 플래그). | `InsnGen.java:700,811`, `NameGen.assignArg` |
| G2 | 괄호를 연산자 우선순위가 아니라 플래그로 결정한다. | `InsnGen.java:78-81`, `ConditionGen.isWrapNeeded` |
| G3 | CodeShrink의 재배치 검사가 SSA가 아닌 레지스터 번호 기반이라 보수적이고 불안정하다. | `ArgsInfo.java:87-127` |
| G4 | 메서드 인라인이 다른 클래스를 강제로 처리해서, 결과가 처리 순서에 따라 달라진다. | `InlineMethods.java:62-71` |
| G5 | 난독화 별칭에 쓰는 전역 카운터 때문에 출력이 처리 순서에 의존한다. `getBaseName`에 버그가 있다(`cls`를 써야 할 곳에 `currentCls`). | `DeobfAliasProvider.java:97` |
| G6 | 루프 라벨이 변수 이름과 충돌할 수 있다. | `NameGen.java:82` |

### 2.8 에러 정책

- `DepthTraversal`이 모든 예외와 StackOverflow를 catch하고, 해당 메서드의 남은 패스를 전부 건너뛴다(`DepthTraversal.java:20-29`).
- 경고·에러 주석을 남기는 호출이 약 94곳이다. 기본 결과가 "틀렸지만 그럴듯한 코드"다.

---

## 3. 해결 설계

### 3.1 입력 · IR → `engine::dex`, `engine::ir`

- **입력**: 파일은 mmap하고, zip에서 푼 것은 `Arc<[u8]>`로 둔다. `DexFile<'a>` 위의 zero-copy 뷰(`ClassDef<'a>`, `CodeItem<'a>`, `Insn<'a>` 이터레이터)로 읽는다. 차용 수명은 컴파일러가 강제한다(jadx의 암묵적 `copy()` 계약을 대체). [I1]
- **interning**: dex마다 문자열·타입·proto를 한 번만 전역 interner에 넣는다(`StrId`, `TypeId`, `ProtoId`). [I2]
- **2단 저장소**: [I3, P1, P3]
  - `Program`: 로드 후 불변. `IndexVec<ClassId, ClassDecl>`, `MethodDecl`, `FieldDecl`. 클래스 간 정보(사용처, 의존, 인라인 템플릿, 리네임)는 id로 찾는 사이드 테이블에 둔다.
  - `MethodBody`: 메서드마다 그때그때 만드는 arena. `IndexVec<InsnId, Insn>`, `IndexVec<BlockId, Block>`, `IndexVec<ValueId, Value>`. 코드 생성이 끝나면 drop한다.
- **참조는 포인터 대신 id**: 역참조는 저장하지 않거나 중앙 `DefUse` 구조 하나에서만 관리한다. `InsnId`는 조밀하게 매기고, 오프셋은 `offset → InsnId` 맵으로 따로 둔다. [I3, I4]
- **속성**: 플래그는 `u64`/`u128` 비트셋, 타입 있는 속성은 패스별 사이드 테이블에 둔다. 범용 `IdentityHashMap`은 금지. [I5]
- **전역 static 가변 상태 금지.** 카운터가 필요하면 단계 컨텍스트에 넣는다. [I6]
- 입력 트레이트는 인덱스 기반(`class_count()`, `class(i)`)으로 둬서 병렬 파싱이 가능하게 한다.
- Java `.class`와 smali는 D8을 거치지 않고 같은 `RawMethod` 수준으로 직접 낮춘다(나중 단계).

### 3.2 성능 아키텍처 → `engine::driver`, `engine::index`

**단계 (모두 rayon 병렬)** [P1, P4]
1. **선언 파싱**: 클래스 단위로 병렬 처리한다.
2. **요약 패스**: 메서드별 원시 명령어를 훑어 불변 `MethodSummary`를 만든다. 사용처, 의존, 인라인 템플릿(id로만 구성), 상수 값이 들어가며 `Program`에 병합한다.
3. **전역 결정**: 리네임과 난독화 별칭을 순차·결정적으로 정한다. [G5]
4. **클래스별 디컴파일**: `Program`과 요약만 읽고, 자기 arena만 소유한다. 다른 클래스를 처리하지 않는다. [G4]

**메모리** [P2, P3]
- 결과는 채널을 거쳐 디스크로 스트리밍한다. 코드 RAM 캐시는 기본값에서 끈다.
- 동시에 처리 중인 클래스 수에 상한을 둬서 최대 메모리를 `스레드 수 × 최대 메서드 arena`로 예측할 수 있게 한다.
- 클래스 간 IR 참조는 구조적으로 불가능하다. 인라인 템플릿은 직렬화 가능한 값이다.

**시간** [P5, P6, P8]
- 재귀를 금지한다. 모든 그래프 순회는 명시적 스택이나 작업 목록으로 한다.
- 지배자, 후지배자, 루프, 도달 가능성은 비트셋으로 한 번 계산하는 `Analysis` 구조체에 둔다. CFG 버전이 바뀌면 무효화한다.
- 실패해도 재실행하지 않는다. 그 메서드만 한 단계 낮은 출력 모드로 내린다(3.8).
- **디스크 캐시**: `(class bytes hash, engine version, options hash)`를 키로 결과를 저장한다. 같은 APK를 다시 열면 디컴파일하지 않는다.

**검색 (2단계)** [P7]

Everything(voidtools)에서 가져올 원칙:
- 파일시스템을 순회하지 않고 NTFS의 MFT(파일 목록 테이블)를 통째로 읽는다.
- 이름만 연속된 메모리 버퍼 하나에 압축해 두고, 질의마다 그 버퍼를 멀티스레드로 선형 스캔한다. 복잡한 인덱스 없이 메모리 대역폭으로 승부한다.
- USN 저널로 바뀐 것만 반영한다.
- 정렬된 뷰를 미리 만들어 둔다.
- 입력할 때마다 이전 질의를 취소한다.

redex 적용:
1. **디컴파일 없이 하는 검색**: 로드 직후 바로 쓸 수 있다.
   - **MFT에 해당하는 것은 dex 테이블이다.** `string_ids`, `type_ids`, `method_ids`, `field_ids`는 이미 전체 목록이다. 클래스를 파싱하지 않고 이 테이블만 읽는다.
   - 모든 이름과 문자열 상수를 **연속된 버퍼 하나**(`Vec<u8>` + 오프셋 배열 + 소유자 id 배열)에 소문자 사본과 함께 모은다. 질의는 rayon으로 구간을 나눠 `memchr::memmem`(SIMD)로 선형 스캔한다. 인덱스가 필요 없다.
   - 숫자 상수, 참조 관계(호출자·피호출자, 필드 읽기·쓰기)는 `MethodSummary`에서 뽑은 역참조 테이블(id → id 목록)로 바로 찾는다.
   - 이름 순, 패키지 순 정렬 뷰를 미리 만든다. 결과는 처음 N개를 먼저 스트리밍하고, 새 질의가 오면 이전 질의를 취소한다.
2. **코드 전문 검색**:
   - 디컴파일 결과를 클래스별 파일이 아니라 **하나의 연속된 코드 저장소 파일**(`code.bin` + 클래스 오프셋 표)로 디스크에 쓰고 mmap한다.
   - 기본은 Everything처럼 **SIMD 병렬 선형 스캔**이다. 대형 앱의 코드도 수백 MB 수준이라 메모리 대역폭으로 충분히 빠를 것으로 본다(M8에서 측정).
   - 측정해서 느리거나 정규식 비중이 크면 **trigram 인덱스**(codesearch/zoekt 방식)를 추가해 후보 클래스를 먼저 좁힌다.
   - USN 저널에 해당하는 것은 클래스 해시다. 해시가 바뀐 클래스만 다시 디컴파일하고 다시 색인한다.
   - 아직 디컴파일되지 않은 클래스는 백그라운드 큐에서 우선순위를 올려 처리하고, 진행률을 표시한다.
   - 지금(디스크 캐시 전): `Session::search`가 최상위 클래스를 파일 경로 순으로 256개씩 풀 스레드에서 써 보며 찾는다(`engine::search`, `Classes::search`). 맞은 곳은 차례대로 흘려보내고, 진행률·취소·개수 제한을 둔다. 결과는 일괄 출력에 grep한 것과 같다(rapym `getSharedPreferences(` 49건, 약 30초). 세션은 스레드를 둘 이상 쓰고, 한 스레드는 요청에만 답한다. 그래서 검색 중에도 클래스 요청은 수십 ms 안에 답한다. GUI 검색 패널(Ctrl+Shift+F)과 MCP `search_code`가 이것을 쓴다. MCP 서버는 stdin을 따로 읽으므로, 검색 중에도 취소(배치 안의 요청도)를 받고, `ping`에 답하고, 진행을 알린다. stdin이 닫히면 클라이언트의 종료로 본다(MCP stdio 종료 절차). 그때 도는 도구는 답 없이 멈추고, 그 뒤로는 도구를 부르지 않는다(이미 읽은 호출도 답하지 않는다). 이미 읽은 다른 요청에는 답한다. 그래서 파이프로 쓰는 스크립트는 답을 받을 때까지 입력을 열어 두어야 한다. 같은 API 아래에서 디스크 캐시를 쓴다(아래).
   - 디스크 캐시(`engine::cache`, `Session::open_cached`): GUI와 MCP는 사용자 캐시 디렉터리(`%LOCALAPPDATA%`, `~/Library/Caches`, `$XDG_CACHE_HOME` 아래 `<제품 id>/code`)에 입력마다 저장소를 둔다. 키는 형식 번호, 엔진 빌드(`build.rs`가 엔진 소스·`engine/data`·`Cargo.lock`·`Cargo.toml`·프로필·`rustc -vV`를 해시한 `ENGINE_BUILD`), 쓰는 글을 바꾸는 옵션(`driver::written_by`), 입력 파일마다 이름(글에 적힌다)과 전체 바이트의 SHA-256이다. 키를 만든 뒤 입력이 바뀌면(길이·수정 시각을 연 앞뒤로 비교) 그 세션은 저장소를 쓰지 않는다. 저장소는 `code.bin`(글을 이어 붙임)과 `index.bin`(최상위 클래스마다 자리·길이·CRC, 실패한 중첩 클래스와 그 메시지, 레코드마다 CRC)으로 이루어지고, 글을 쓴 다음 레코드를 쓴다. 열 때 잘리거나 CRC가 틀린 레코드부터 뒤를 버리고, 읽을 때 글의 CRC가 다르면 다시 쓴다. `Classes::text`는 저장소에 있으면 거기서 주고, 없으면 써서 넣는다. 클래스마다 쓰는 일이 앞의 요청과 무관하므로 저장한 글은 새로 쓴 글과 같다(`engine/tests/cache.rs`). 같은 입력을 동시에 연 두 번째 세션은 잠금(`lock`) 때문에 저장소 없이 연다. 저장소는 키 이름(소문자 16진 32자)의 디렉터리(링크 아님)로 이 형식의 `index.bin`과 `lock`이 있는 것뿐이고, 루트의 다른 것은 건드리지 않는다. 저장소를 열 때 다른 저장소들이 1 GiB에서 이 저장소 크기와 자랄 여유 32 MiB를 뺀 것보다 크면 가장 오래 안 쓴 것부터 비우고(16개 상한; 다른 세션이 잠근 것은 남김; 잠금을 쥔 채 두 파일을 지우고, 디렉터리와 `lock`은 남겨 다른 세션이 쥔 잠금을 지우는 일이 없게 함), 연 저장소는 남은 것들이 두고 간 만큼까지만 자란다. 32 MiB 자랄 때마다, 그리고 모자라 못 넣을 때 30초에 한 번 같은 방식으로 다시 비우고 몫을 다시 정한다. `lock`만 남은 디렉터리는 비운 지 7일 뒤(비울 때 `lock`의 수정 시각을 갱신) 잠금을 쥔 채 `lock`에 `gone`을 써 두고 지운다(그 사이 그 파일을 연 세션은 잠근 뒤 자기 핸들로 `gone`을 읽고 저장소 없이 연다. 지우기가 실패하면 표시를 되돌리고, 프로세스가 죽어 표시만 남은 경우 그 이름의 파일이 자기가 쥔 것(자기 핸들을 경로 파일보다 한 바이트 길게 늘리면 경로에서 그 길이로 보임)이면 표시를 지우고 쓴다. 정리하는 쪽도 남은 표시는 같은 방식으로 가려 지우고, 잠근 뒤 7일이 지났는지 다시 본다. 지우기가 디렉터리 앞에서 끊겨 빈 채 남은 키 디렉터리도 7일 뒤 지운다). 저장소 하나가 혼자 상한 이상이면 크기 때문에 다른 저장소를 비우지 않는다. 저장소 하나가 혼자 상한을 넘으면 다시 보지 않는다. 빌드 해시에는 워크스페이스 `Cargo.toml`, `.cargo/config.toml`, 환경의 `CARGO_PROFILE_*`도 들어간다. 환경 변수 `<제품 id>_CODE_CACHE=off`(대문자, `engine::cache::switch`)면 저장하지 않는다. 쓰기가 실패하면(디스크 가득) 그 뒤로 쓰지 않는다. rapym `getSharedPreferences(` 검색: 처음 28.1초, 다시 연 세션에서 0.5초(49건 같음, 저장소 232 MB). 아직 없는 것: 처음 열 때 미리 채우기(백그라운드 큐), 코드 위치 메타데이터 저장(메타데이터 자체는 3.7).

### 3.3 CFG · 예외 → `engine::ir::cfg`

- 엣지 종류를 명시한다: `Normal`, `Exceptional { handler, from_insn }`, `Synthetic`. [C1]
- **던질 수 있는 명령어가 블록을 끝내는** Dalvik 방식으로 블록을 나눈다. 예외 엣지는 실제로 던지는 지점에서 핸들러로 잇는다. splitter 모델은 쓰지 않는다. [C1, S2]
- 의미 CFG와 구조화 준비 단계를 분리한다. pre-header, break/continue 블록, return 복제는 SSA와 타입 추론 **뒤** 별도 단계에서 한다. [C2]
- 지배자는 Cooper-Harvey-Kennedy 알고리즘을 유지한다. 대형 메서드에는 semi-NCA를 검토한다. [C4]
- `verify_cfg()`(디버그와 CI에서 매 패스 후 실행): pred/succ 대칭, 단일 진입, 종결 명령어의 대상과 엣지 일치, 도달 가능성.

### 3.4 SSA · 변수 → `engine::ir::ssa`, `engine::passes::vars`

- Cytron 방식의 pruned SSA를 유지한다. phi는 블록 파라미터나 사이드 테이블로 둔다.
- 예외 핸들러 phi는 각 던지는 지점의 live-out에서 정확하게 받는다. [S2]
- **out-of-SSA 단계를 따로 둔다**: 간섭 그래프와 타입 호환성을 함께 보고 변수를 합친다. phi 연결만으로 Java 변수를 정하지 않는다. 이름과 선언 위치도 여기서 정한다. [S1]
- 선언 위치는 모든 def/use를 감싸는 리전 트리의 최소 공통 조상(LCA)과 definite assignment 분석으로 정한다.
- `verify_ssa()`: def가 use를 지배하는지, phi 인자 수가 선행 블록 수와 같은지, 끊긴 use가 없는지 확인한다.

### 3.5 타입 추론 · 캐스트 → `engine::types`

- **제약 기반 추론** [T1, T2, T6]
  - 타입 변수는 SSA 값마다 하나씩 둔다.
  - 제약 종류: `assign ⊑ var`, `var ⊑ use_expected`, `array(elem)`, phi·move 동치.
  - 3단계로 푼다.
    1. **원시 종류**(int, float, bool, ref, wide): 유한 집합 격자와 union-find로 푼다.
    2. **참조 타입**: 클래스 계층에서 lub/glb를 구한다. 인터페이스는 교차 타입으로 다룬다.
    3. **제네릭**: 별도 정제 단계로 둔다. 여기서 실패해도 (1)과 (2)는 깨지지 않는다.
- **격자**: 전순서 비교자 대신 진짜 `join`/`meet`을 쓴다. 클래스 계층 데이터는 jadx의 `core.jcst`를 데이터로 포팅해 `include_bytes!`로 넣는다.
- **변환을 IR의 1급 노드로**: 사용 엣지마다 `expected_type`을 기록하고, `Coerce { Widen | Box | Unbox | Downcast | OverloadDisambig }`를 명시적으로 삽입한다. [T1, T3]
- **캐스트 제거 = 그 맥락에서 암묵 변환임을 증명**하는 것으로 정의한다. 맥락은 대입, 호출(JLS 15.12 1~3단계), 문자열 연결, 수치 승격이다. [T3, T5]
- **JLS 오버로드 해석을 순수 함수 하나로**: `resolve(call_site, arg_static_types) -> MethodId`. 캐스트 필요 여부 판단과 출력 검증에 같이 쓴다. [T4]
- 문자열 연결 변환은 `append` 오버로드 기준으로 인자 타입을 맞춘다. 맞출 수 없으면 StringBuilder 형태를 유지한다. [T5]
- 땜질 체인 대신 단일 solver를 쓰고, 풀리지 않으면 "여기 캐스트 삽입"으로 완화한다. 탐색 한도는 결정적으로 고정한다. [T6]
- 추론이 끝난 뒤 타입을 바꾸는 패스는 반드시 `verify_types()`를 다시 통과해야 한다. [T7]

### 3.6 구조 복원 → `engine::structure`

**뼈대: Ramsey "Beyond Relooper"(2022) 방식의 지배자 트리 구조화** [R1, R6, R7]
- 환원 가능한 CFG에서는 **항상 성공**한다. 결과는 중첩된 `block`/`loop`와 `break L`, `continue L`이고, Java의 `label: { … break label; }`와 정확히 대응한다.
- 전방 엣지는 fall-through나 `break L`로, 후방 엣지는 `continue L`로 바뀐다. **모든 엣지가 구성상 출력에 반영된다.**
- 역후위순서(RPO)로 반복 구현하고 재귀는 쓰지 않는다. [P8]

**정제 패스**: 의미를 보존하는 트리 재작성만 허용한다. 실패하면 라벨 형태를 그대로 둔다(여전히 올바른 Java). [R2, R3, R10]
1. `L: { if (c) break L; X }` → `if (!c) X`, if/else 복원
2. 라벨 루프 → while, do-while, for, for-each
3. `&&`/`||` 병합: DREAM의 reaching-condition 개념을 불리언 IF 블록에만 제한해 쓴다(SAT 없음).
4. switch와 fall-through: 인접한 case 블록으로 구성한다. switch over string, enum switch 복원.
5. 삼항 연산자
6. 쓰이지 않는 라벨 제거. 라벨은 **실제로 빠져나가는 루프나 블록**에 단다(jadx R2 버그를 구조적으로 제거).

**비환원 CFG** [C3, R6]
- 복제 예산 안에서 노드를 분할한다.
- 그래도 안 되면 디스패처로 바꾼다: `int state; L: while (true) switch (state) { … }`. 코드를 버리지 않는다.

**예외를 구조 제약으로** [R5]
- 구조화 **전에** try 범위(같은 핸들러 집합으로 병합한 보호 구간)를 계산하고, 이를 단일 진입 리전으로 취급한다(Vineflower 방식).
- 단일 진입이 아니거나 연속되지 않은 범위는 같은 핸들러를 가진 `try` 여러 개로 나눈다. 코드를 옮기지 않는다.

**finally는 선택적이고 검증된 재작성** [R9]
- 기본값은 항상 올바른 `catch (Throwable t) { …; throw t; }` 형태다.
- 구조화된 트리에서 중복된 꼬리를 찾아 `finally`로 바꾸되, 구조와 SSA 값 비교로 동치를 확인한 경우에만 바꾼다.
- 부분적으로만 일치하면 중복을 그대로 남긴다. 삭제는 금지다.

**검증** [R7]
- 구조화된 AST를 다시 CFG로 낮춰 입력 CFG와 동형인지 검사한다(빈 블록과 합성 블록은 무시).
- 최소 조건: 모든 블록이 정확히 한 번 출력되거나, 의도적 복제로 기록돼 있어야 한다. 모든 엣지는 다음 중 정확히 하나에 대응해야 한다: fall-through, `break L`, `continue L`, case 분기, return/throw, 감싸는 try의 예외 엣지.
- 전역 "처리됨" 플래그는 금지한다. 블록 소유는 arena에서 리전으로, 이동은 검사되는 연산으로만 한다.

### 3.7 단순화 · 코드 생성 · 이름 → `engine::passes`, `engine::codegen`

- 표현식 트리는 **코드 생성 시점의 순수 뷰**로만 만든다. `InsnWrapArg`처럼 IR을 제자리에서 감싸는 방식은 쓰지 않는다. [G3]
- 재배치 가능 여부는 효과 모델(힙 읽기·쓰기, 예외 가능성, 모니터)과 SSA 의존으로 판정한다. 레지스터 번호는 쓰지 않는다. [G3]
- 핍홀 재작성은 작은 패턴 규칙으로 구조화 전에 하고, 미관용 규칙만 구조화 뒤에 둔다.
- **코드 생성은 순수 함수** `&IR -> (String, Metadata)`다. 이름 결정은 전부 그 전 단계에서 끝낸다. [G1]
- 괄호는 Java 연산자 우선순위 표로 정한다. [G2]
- `CodeWriter`는 `String` + `Vec<(offset, Annotation)>` + 줄 매핑으로 구성한다. 메타데이터는 CLI에서도 처음부터 만든다(검색과 GUI 탐색의 기반).
- 코드 위치 메타데이터의 현재 구현은 `engine::meta`(`Classes::meta`, `Session::class_meta`)다. 작성기가 글을 여러 번 고쳐 쓰므로 쓰는 중에 자리를 달 수 없어, 다 쓴 글을 Java 렉서로 다시 읽어 자리(바이트 오프셋)를 단다. 무엇을 가리킬지는 바이트코드에서 모은 것(`driver/known.rs`의 `Known`: 파일의 클래스·필드·메서드 선언과, 메서드마다 그 코드가 가리키는 클래스·필드·메서드를 호출 순서대로)과 맞춘다. 선언은 이름·매개변수 수·매개변수의 단순 타입(타입 변수는 경계로 소거, 메서드 자신의 변수가 클래스 변수에 묶이면 그 경계까지)으로 맞춘다. 생성자는 바이트코드에만 있는 앞 매개변수(선언이 말하는 대로: 내부 클래스면 바깥 인스턴스 하나, enum이면 `String, int`, static·최상위·인터페이스 멤버·record·인터페이스면 없음)를 뗀 나머지 타입으로 맞춘다. 쓰임은 그 메서드의 참조 → 파일 전체 참조 순으로 하나만 맞을 때만 단다. 수식어 없는 이름은 감싼 클래스 중 그 이름의 참조(그 클래스나 상위 타입의 것)가 있거나 그 이름을 선언한 가장 안쪽 것의 멤버로(선언만 있고 맞는 참조가 없거나, 상위 타입을 다 알지 못해 그 클래스가 가질 수도 있는 참조가 있으면 비움), 그런 클래스가 없으면 static import 클래스의 멤버로만 단다. 익명 클래스(`new X(…) {`), 지역 클래스(메서드 안의 `class L … {`), enum 상수 본문 안의 수식어 없는 이름은 달지 않는다(그 클래스·상위 타입·바깥 클래스 중 어느 것인지 모름). `클래스.이름`은 그 클래스와 상속 관계인 클래스의 멤버로만 단다. 같은 이름·같은 인자 수 오버로드를 순서로 짝짓지 않는다(중첩 호출·뒤집힌 분기에서 엇갈림). 타입 자리가 아닌 곳에서 `.` 앞의 필드 이름은 클래스·패키지보다 먼저 필드로 본다(Java의 변수 > 타입 > 패키지). 타입 자리인지는 이름 전체(`a.b`)와 타입 인자 뒤를 보고 정한다. 타입 자리의 이름 전체는 첫 부분이 지역 변수 이름이어도 패키지·클래스 이름이고(타입 이름은 변수가 아님), 소문자 첫 부분 뒤가 그 클래스의 중첩 클래스로 풀리지 않으면 첫 부분은 패키지로 본다. 타입만 오는 자리(`b x`, `b[] x`, 값이 시작하는 자리의 캐스트 `(b) o` — `if (b) f()`처럼 `(` 앞이 이름·키워드·`)`면 캐스트가 아님 —, 타입 인자 `List<b>`, `new X<b>()`, `x.<b>m()`, `instanceof b`, `b.class`, `b::new`, `b<c>::new`)의 이름은 클래스로 본다(타입 변수는 이름으로 세지 않음). 타입 인자가 붙은 이름은 뒤에 선언 이름과 `=`·`;`·`:`가 올 때만 선언으로 본다(`f(a < b, c > d)`는 아님). 코드 안의 타입 인자에는 `&`가 없고(`a < b && c > d`는 조건), `[`는 `]` 앞에서만, `?`는 와일드카드로만 받는다. 머리의 타입 뒤에 선언된 이름(record 구성 요소 `b a,`)은 타입으로 보지 않는다. 메서드 핸들·콜사이트가 가리키는 멤버도 참조로 모은다. 클래스 이름은 감싼 클래스와 그 멤버 클래스, import, 유일한 단순 이름, 패키지, `java.lang`, 입력·플랫폼 클래스 순으로 푼다. 지역 변수는 블록 범위로 보고(괄호 안 선언은 뒤 블록), 그 범위에서 같은 이름은 클래스·필드로 달지 않는다. 틀리게 다느니 비워 둔다. testapp `out/all.apk`(simple 모드, 최상위 파일 335개)에서 이름 5426개 중 5383개(99.2%)를 0.4초에 단다. 남은 것은 상수로 접힌 플랫폼 필드(`Double.NaN`), 작성기가 만든 플랫폼 호출(`System.arraycopy`), 입력에 없는 클래스 등이다. GUI는 `class_code`(글과 UTF-16 자리의 표시들, 키는 `c:`/`f:`/`m:` + 원래 이름)로 받아, 표시된 클래스는 그 클래스로, 필드·메서드 쓰임은 그 클래스 파일의 선언 줄로 이동한다. 그 파일에 선언이 없으면(상속받은 멤버) Java가 찾는 순서로 입력의 상위 타입을 본다(메서드는 상위 클래스 사슬 다음 인터페이스 — 선언한 인터페이스 중 다른 것이 상속하지 않는 가장 구체적인 것 —, 필드는 인터페이스 다음 상위 클래스; 최대 64개; `gui/ui/core/members.js`). 찾는 동안 다른 클래스를 열면 그 이동은 버린다. 표시 없는 단어는 이전처럼 창 쪽 해석기로 클래스만 링크하고, 표시 계산이 실패한 파일은 글과 그 사실(`unmarked`)만 받는다. 아직: 저장소(`code.bin` 옆)에 함께 두기, 참조 찾기.
- import와 이름 충돌 규칙은 `ClassGen.useClassInternal`(`ClassGen.java:708-858`)을 그대로 포팅한다.
- 라벨과 변수 이름은 같은 이름 공간에서 충돌을 검사한다. [G6]
- `RenameVisitor`와 `NameMapper`의 유효성 규칙은 초기에 포팅한다. 이게 없으면 난독화 APK의 출력이 컴파일되지 않는다.
- 난독화 별칭(`--deobf`)은 결정적 순서로 정한다. `getBaseName` 버그는 고치되, 골든 비교를 위해 jadx 호환 스위치를 둔다. [G5]

### 3.8 에러 정책 → `engine::Error`, `engine::diag`

- 메서드마다 `engine::Result<MethodOutput>`을 쓰고(`engine::Error`의 variant), 진단은 자유 문자열 대신 구조화된 `engine::diag::Diagnostic` enum으로 남긴다.
- **단계적 폴백**은 메서드 단위로, 중앙에서 결정한다. [R8, 2.8]
  1. 전체 정제 결과
  2. 라벨 블록 뼈대만
  3. 디스패처 루프 형태
  4. 원시 명령어 덤프 (디버그용 최후 수단)
- 경고는 출력 주석과 별도로 JSON 리포트로도 낸다. "조용히 틀린 코드"는 검증기 실패로 잡는다.
- **출력 한도.** 시그니처가 쓰일 때마다 반복되므로 작은 입력도 아주 큰 텍스트를 만들 수 있다. 두 겹으로 막는다.
  - 클래스·메서드 한도: `--max-class-text`(기본 64M), `--max-method-text`(기본 16M). `0`은 무제한. 실제 앱에서 가장 큰 클래스(9.1 MB)의 약 7배다. 넘은 클래스는 실패로 보고하고, 더 큰 값을 주라는 안내를 낸다. 메서드 본문은 한도에서 잘라 주석을 남긴다. 메서드 텍스트를 다듬는 일의 한도는 `--max-tidy-work`(기본 32M 단계)다. 이 한도는 다듬기 한 번마다 따로 걸린다(본문 쓰기, 마무리, restructure 패스, 그리고 메서드가 따로 쓰는 보조 메서드마다 한 번씩). 넘으면 그 다듬기는 하기 전 텍스트를 그대로 쓴다.
  - 멤버를 찾는 일의 한도: dex마다 `--max-lookups`(기본은 그 dex가 쓸 수 있는 텍스트의 4배, `0`은 무제한). 호출이 부르는 메서드의 키·서술자, 오버로드, 그것을 선언하거나 이름을 바꾸는 상위형, 캐스트·배열 저장이 검사하는 상위형을 찾을 때 지나는 이름의 바이트를 센다. 실제 앱은 호출마다 키 하나 정도를 쓴다(rapym은 한도의 일부만 씀). 바닥나면 그 뒤 호출은 오버로드 캐스트와 선언된 예외 없이 쓴다. 어딘가에서 이름이 바뀐 멤버는 dex의 이름 그대로 쓰고 `/* name as in the dex: out of lookup work */`를 붙인다(애노테이션 원소도 같다; 다른 멤버의 이름일 수 있다). 캐스트, 배열 저장, 제네릭 반환은 `Object`(`Object[]`)를 거친다(Java는 타입과 상관없이 이것을 받는다). 선언 쪽은 예산을 쓰지 않는다. 클래스가 스스로 선언한 멤버의 이름은 그 클래스에서만 찾고, 재정의하는 메서드(`@Override`, 접근 넓히기, 브리지)는 상위형 256개, 큐 16384개라는 고정 상한 안에서 찾는다. dex마다 경고 `lookups_out`을 한 번 낸다. 어느 호출이 영향을 받는지는 클래스를 쓰는 순서에 따라 달라진다.
  - 입력 비례 예산: dex마다 `16 KiB + 64 × 크기`(v41 컨테이너는 sub-dex 전체가 예산 하나를 나눠 쓴다), class 파일 전체에 `4 MiB + 64 × 크기`. 실제 dex는 크기의 8.2배, 생성 코드 형태의 dex는 9.2배까지 쓴다(예산은 64배). 예산은 dex끼리 나누지 않으므로, 폭탄 dex는 자기 클래스만 실패시킨다(메시지 "beyond what its code may produce"). 실패한 시도는 따로 둔 예산에서 뺀다.
  - 예산에 세는 크기는 압축을 푼 크기와, 입력에서 실제로 차지한 바이트의 16배 중 작은 쪽이다(중첩 아카이브는 압축률을 곱해 간다). 0을 덧붙여 압축으로 부풀린 dex는 예산을 얻지 못한다. 실제 dex·class 파일은 크기의 0.15배 아래로 압축되지 않는다.
  - 바이너리 XML은 문서마다 `4 KiB + min(64 × 압축 크기, 8 × 크기)`까지 쓴다(실제 최대 13.8배, 2.3배). 압축 크기는 헤더 값이 아니라 다음 헤더까지 실제로 차지한 바이트로 센다. 문서끼리 예산을 나누지 않으므로, 자기 예산을 넘은 문서는 `-j`와 순서에 상관없이 똑같이 거부된다. 다만 입력 전체의 공유 예산(64 MiB + 64 × 입력 크기)이 바닥나면, 그 뒤 어떤 엔트리가 빠지는지는 읽는 순서에 따라 달라진다(엔트리를 읽다가 바닥나면 "left out: the input's entries have expanded to all the input may", XML을 디코딩하다가 바닥나면 "decoded XML beyond what the whole input may expand to").
  - 최대 메모리는 대략 스레드 수 × `--max-class-text`다. 출력은 예산이 묶지만, 동시에 쓰는 클래스들은 각자 한도까지 쓸 수 있다.
- **서버에서 쓸 때.** 위 한도는 메모리와 출력 크기를 입력에 비례하게 묶을 뿐, 시간과 전체 자원을 보장하지 않는다. 신뢰할 수 없는 입력을 받는 서비스는 컨테이너 메모리 한도(예: `docker run --memory`), 실행 시간 제한(`timeout`), 출력 디스크 할당량을 함께 건다.

### 3.9 리소스 → `engine::res` (후순위)

- AXML과 ARSC 파서는 직접 작성한다(cursor 읽기나 `zerocopy`). sparse, offset16, compact 엔트리를 지원한다.
- `res-map.txt`와 attrs 데이터는 빌드 시 `phf` 맵으로 만든다.
- zip은 `zip`이나 `rawzip`으로 다루되, 변조된 APK에 견뎌야 한다. ZipSecurity 수준의 크기·개수·비율 제한과 경로 정화를 적용한다.
- 순서: 매니페스트 → arsc와 `values/` → 나머지. Gradle 내보내기, AAB proto, 9-patch는 보류한다.

### 3.10 병목별 개선 요약

목표는 jadx와 **같거나 더 많은 정보**를 내면서 더 빠르고 가볍게 만드는 것이다.

> 상태: 이 표의 모든 행은 `가설`이다. "효과(가설)" 칸은 측정 전 예상일 뿐이고 채택 근거가 아니다. 각 행은 0.2 규칙대로 jadx 기준선과 비교 측정한 뒤 `실측` 또는 `기각`으로 바꾸고, 결과 파일 경로를 적는다.

| # | 병목 | jadx 방식 (근거) | redex 방식 | 정보 | 효과(가설) |
|---|---|---|---|---|---|
| B1 | 입력 로드 | DEX 전체를 `byte[]`로 힙에 올리고, zip 엔트리마다 복사본을 만든다 (`DexFileLoader.java:66`, `JadxZipParser.java:325`) | 파일은 mmap, zip에서 푼 dex만 `Arc<[u8]>`. zero-copy 뷰 | 동일 | 힙 사용 감소, 로드 시간 단축 |
| B2 | 문자열·타입 | 문자열을 매번 MUTF-8로 디코딩하고 `ArgType`을 매번 새로 만든다 (`SectionReader.java:173`, `ArgType.java:92`) | 전역 interner(`StrId`, `TypeId`). 비교는 정수 비교 | 동일 | 메모리 감소, 비교·해시 비용 감소 |
| B3 | 전 노드 선생성 | 모든 Class/Method/Field 노드와 Info 객체를 먼저 다 만든다 (`JadxDecompiler.java:120-140`) | 선언은 압축 `IndexVec`(SoA), 본문 IR은 필요할 때만 만든다 | 동일 (선언 정보 전부 유지) | 상주 메모리 감소 |
| B4 | 사전 단계 | 전 클래스를 단일 스레드로 순회한다 (`RootNode.java:371-391`) | 메서드별 `MethodSummary`를 rayon으로 병렬 생성한 뒤 병합 | **더 많음**: 사용처·의존·상수에 더해 역참조 테이블(호출자·피호출자, 필드 읽기·쓰기)을 미리 만든다 | 코어 수에 비례해 단축 |
| B5 | 의존 클래스 처리 | 의존 클래스를 다시 처리하고 해제하지 않는다 (`ProcessClass.java:48, 64-66`) | 불변 요약만 참조한다. 다른 클래스를 처리하지 않는다 | 동일 (인라인·필드 초기화 정보는 요약으로 제공) | 중복 작업 제거, 많이 참조되는 클래스의 IR 상주 제거 |
| B6 | 클래스 간 IR 참조 | Pinned 속성이 다른 클래스의 IR을 붙잡는다 (`AttributeStorage.java:153`) | 직렬화 가능한 `InlineTemplate`(id만 사용) | 동일 | 누수성 메모리 제거 |
| B7 | IR 표현 | 명령어·인자마다 객체, 노드마다 HashMap, 역포인터를 수동 동기화한다 (`InsnNode.java`, `AttributeStorage.java`) | 메서드별 arena + 정수 id + 비트셋 플래그 + 사이드 테이블. 처리 후 통째로 drop | 동일 | 객체 오버헤드·GC 제거, 캐시 효율 향상 |
| B8 | 결과 보관 | 모든 클래스의 코드 문자열과 메타데이터를 RAM 캐시에 둔다 (`JadxArgs.java:67`) | `code.bin` + 메타데이터를 디스크에 스트리밍하고 mmap으로 읽는다 | 동일 (정의·참조 위치 메타데이터 보존, 탐색 기능 동일) | 앱 크기와 무관하게 RAM 거의 일정 |
| B9 | 재오픈 | 기본은 메모리 캐시라 다시 열면 다시 디컴파일한다 (디스크 캐시는 GUI 옵션) | `(class hash, engine version, options hash)` 키의 디스크 캐시가 기본. 바뀐 클래스만 다시 처리 | 동일 | 재오픈 시 즉시 |
| B10 | SSA 버전 매기기 | 버전마다 변수 전체를 훑는다, O(n²) (`MethodNode.java:588`) | 카운터, O(1) | 동일 | 대형 메서드에서 큰 단축 |
| B11 | 경로·도달 질의 | 캐시 없는 `isPathExists` DFS를 중첩 루프에서 호출, `canInsertBreak`는 메서드 시작부터 경로를 훑는다 (`LoopRegionMaker.java:620-641`) | RPO 번호, 지배자 트리, 도달성 비트셋을 1회 계산한 뒤 O(1)~O(n/64) 질의 | 동일 | O(n²~n³) → 거의 선형 |
| B12 | CFG 수정 반복 | 최대 max(100,n)회 수정하고 매번 지배자를 다시 계산한다 (`BlockProcessor.java:66-78`) | 의미 CFG 1회 구축, 구조화 준비 1회, `Analysis`는 CFG 버전이 바뀔 때만 무효화 | 동일 | 반복 비용 제거 |
| B13 | 타입 추론 | 10단계 땜질 체인, 단계마다 전체 재전파, 브루트포스 최대 100만 회 (`FixTypesVisitor.java:74-101`, `TypeSearch.java`) | 제약 solver(union-find + 격자 join), 거의 선형. 실패하면 캐스트 삽입으로 완화 | **더 정확**: 사용 지점 변환(Coerce)과 JLS 오버로드 검증 | 최악 경우 시간 대폭 감소 |
| B14 | 실패 시 재실행 | finally 실패 시 파이프라인 전체 재실행, 코드 생성 실패 시 재시작 (`MarkFinallyVisitor.java:472`, `CodeGen.java:42-58`) | 메서드 단위 폴백 단계, 재실행 없음 | **더 많음**: 실패해도 코드를 버리지 않고 낮은 단계로 출력 | 중복 실행 제거 |
| B15 | 재귀 | 깊은 재귀, `StackOverflowError`를 18곳에서 catch하고 해당 메서드를 포기한다 | 명시적 스택·작업 목록으로 반복 구현 | **더 많음**: jadx가 포기하는 대형·심층 메서드도 출력 | 스택 한도 제거 |
| B16 | 동시성 | 클래스별 `synchronized`, 전역 static 잠금 (`ProcessClass.java:47`, `ClassNode.java:310`) | 공유 가변 상태가 없어 잠금 없이 rayon 작업 훔치기 | 동일 (결정적 출력 보장) | 코어 활용률 향상 |
| B17 | 코드 검색 | 클래스마다 즉석 디컴파일 후 `indexOf`나 정규식 (`CodeSearchProvider.java:55-68`) | ① 디컴파일 없이 dex 테이블과 이름 버퍼를 SIMD 스캔 ② `code.bin`을 SIMD 병렬 스캔하고, 필요하면 trigram 인덱스 추가 | **더 많음**: 로드 직후 이름·문자열·상수·참조 검색 가능 | 첫 검색 대기가 거의 사라짐, 메모리 증가 없음 |
| B18 | 진단 | 문자열 주석과 로그 | `engine::diag::Diagnostic` enum + JSON 리포트 | **더 많음**: 메서드별 실패 원인과 폴백 단계를 기계가 읽을 수 있는 형태로 남긴다 | 회귀 추적 쉬움 |

### 3.11 디컴파일 범위 넓히기 → `engine::structure`, `engine::passes`

목표: jadx가 `JADX ERROR`·덤프·"Code restructure failed"로 끝내는 메서드도 **컴파일 가능한 Java로** 낸다.

| 실패 원인 (jadx) | redex 대응 |
|---|---|
| 구조화 실패, 코드 손실 (R1~R8) | Ramsey 뼈대는 환원 가능한 CFG에서 항상 성공한다. 비환원 CFG는 노드 분할 후 디스패처로 낸다. 실패해도 메서드 단위로 한 단계 낮은 형태로 출력한다 (3.6, 3.8) |
| 깊은 재귀와 스택 오버플로 (P8) | 모든 순회를 반복문으로 구현한다 |
| 타입 추론 실패와 UNKNOWN 타입 (T6) | 제약 solver가 풀지 못하면 `Object`에 명시적 캐스트로 완화한다. 컴파일 가능성을 우선한다 |
| 안티 디컴파일 트릭: 불법 opcode, 도달 불가 쓰레기 코드, 겹치는 try 범위, 블록 중간으로의 점프 (#224) | 파싱 단계에서 도달 가능한 명령어만 디코딩한다(재귀 하강, 검증기 방식). 불법 opcode가 도달 가능하면 `throw new VerifyError()` 블록으로 바꾸고 나머지는 계속 처리한다. try 범위는 정규화(병합·분할)한다 |
| finally 추출 실패 (R9) | 기본 `catch (Throwable)` + 재throw 형태로 항상 출력한다 |

측정 지표 (4.4 실APK 세트, jadx와 나란히 비교):
- 완전 구조화된 메서드 비율
- 폴백 단계별 메서드 수
- 출력이 `javac`로 컴파일되는 클래스 비율

### 3.12 가독성 좋은 이름 → `engine::rename::infer`

원칙:
- **근거 기반**: 모든 이름에는 근거(`NameEvidence`)와 신뢰도가 붙는다. 신뢰도가 가장 높은 근거를 쓰고, 근거가 없으면 지금처럼 기계적인 이름을 쓴다.
- **결정적·가역적**: 같은 입력이면 같은 이름을 낸다. 원래 이름 ↔ 새 이름 매핑을 파일로 저장하고, 코드 메타데이터에도 원래 이름을 남겨 탐색할 수 있게 한다.
- **충돌 없음**: Java 키워드, 같은 스코프의 이름, 패키지·클래스 이름과 겹치는지 검사한다(3.7 `NameGen` 규칙). 겹치면 접미사를 붙인다.
- 스타일은 Java 관례(camelCase, 클래스는 PascalCase, 상수는 UPPER_SNAKE)로 통일한다.

**지역 변수·파라미터** (높은 신뢰도 순)

| 근거 | 예 |
|---|---|
| 디버그 정보(LocalVariableTable) | 원래 이름 그대로 |
| Kotlin intrinsics | `Intrinsics.checkNotNullParameter(x, "userId")` → `userId` |
| 오버라이드·구현한 라이브러리 메서드의 파라미터 이름 | `onClick(View v)` → `v` 대신 `view`. 출처는 Android SDK API 시그니처 파일(`api/current.txt`, 파라미터 이름 포함)과 자주 쓰는 라이브러리 소스 jar에서 미리 만든 **파라미터 이름 DB** |
| 값을 넘기는 호출의 파라미터 이름 | `setTitle(x)` → `title`, `new User(a, b)` → 생성자 파라미터 이름 |
| 값을 받은 getter·팩토리 | `x = getUserName()` → `userName`, `x = Foo.create()` → `foo` |
| 대입 대상 필드 | `this.token = x` → `token` |
| 문자열 단서 | 예외·로그 메시지 `"userId must not be null"` → `userId`, `bundle.getString("email")` → `email`, JSON 키 |
| 반복 구조 | `for (User user : users)`, 인덱스는 `i`/`j`/`k`, 반복자는 `it` |
| 타입 | `Context` → `context`, `List<User>` → `users`, `int` → `i` 등 (jadx 수준의 기본값) |

**필드·메서드·클래스 (난독화된 앱)**

| 근거 | 예 |
|---|---|
| Kotlin 메타데이터, `SourceFile` 속성 | 원래 클래스·프로퍼티 이름 (jadx 플러그인과 같은 수준, 기본 포함) |
| `toString()` 문자열 | `"User(id=" + this.f1 + ", name="` → 클래스 `User`, 필드 `id`, `name` |
| 직렬화 주석·키 | Gson `@SerializedName("user_name")`, Moshi `@Json`, `JSONObject.put("email", f2)` → `userName`, `email` |
| Retrofit 주석 | `@GET("users/{id}") m3(...)` → `getUsersById` |
| 접근자 패턴 | 필드만 반환 → `getX`, 필드만 설정 → `setX`, boolean 반환 → `isX` |
| 로그 태그·상수 | `Log.d("LoginActivity", …)`, `TAG = "LoginActivity"` → 클래스 `LoginActivity` |
| Intent·Bundle·SharedPreferences 키 | `putExtra("orderId", f3)` → `orderId` |
| 상속·구현 관계 | 알려진 라이브러리 인터페이스 구현체: `implements Callback` → `XxxCallback` |
| **라이브러리 식별** | 난독화된 OkHttp, Gson, Retrofit, AndroidX 같은 클래스를 바이트코드 구조 지문(메서드 시그니처 형태, 상수, 호출 그래프 해시)으로 원본 라이브러리 버전과 대조해 **원래 이름을 통째로 복원**한다. 지문 DB는 Maven의 라이브러리 jar에서 생성한다 |

**선택: LLM 이름 제안** (기본 꺼짐)
- `engine`은 근거가 부족한 심볼과 그 주변 코드를 `NamingRequest`로 내보내는 훅만 제공한다. 실제 호출은 `mcp`나 앱 층에서 한다.
- 결과는 신뢰도가 낮은 근거로 취급한다. 충돌·키워드 검사를 똑같이 거치고, 매핑 파일에 출처를 표시한다.

측정 지표 (실APK 세트):
- 기계적 이름(`r0`, `i2`, `C0123a`, `m1234a`)이 남은 비율
- 근거 종류별 분포
- 이름 변경 후에도 출력이 컴파일되는지

---

## 4. 검증 체계

### 4.1 코퍼스 수확 (1회, JVM에서)

jadx 통합 테스트는 약 700개다. 상위 카테고리의 파일 수는 others 109, conditions 61, trycatch 60, loops 56, types 47, inner 41, switches 33이다.

1. jadx 테스트 실행에 훅을 달아 테스트마다 다음을 저장한다.
   ```
   corpus/<category>/<Test>/
     in.dex          입력 (javac/d8/smali 결과)
     expected.java   jadx 실제 출력
     asserts.json    containsOne/doesNotContain 등 단언 목록
     has_check       원본 check() 존재 여부
   ```
2. 컴파일러 프로필(dx, d8-j8, d8-j11, ecj, java)별로 수확한다. 그러면 Rust CI에 javac, d8, smali가 필요 없다.
3. `@NotYetImplemented` 26개는 기대 실패 목록으로 관리한다.

### 4.2 Rust 쪽 3단계 판정

| 단계 | 내용 | 용도 |
|---|---|---|
| A | `asserts.json` 단언 통과 | 주 게이트. 포맷 차이에 관대하다. |
| B | `insta` 스냅샷과 jadx 출력 비교 (공백, 괄호, 주석 정규화) | 회귀 감지 |
| C | 출력을 javac로 재컴파일하고 `check()` 실행 (129개) | **의미 검증**. 느린 단계, 야간·수동 실행 |

### 4.3 내장 검증기 (디버그 빌드와 CI에서 매 패스 후 실행)

- `verify_cfg`, `verify_ssa`, `verify_types`
- 구조화 엣지 대응 검사(3.6)
- 오버로드 왕복 검사: 출력의 각 호출을 `resolve()`했을 때 원래 메서드가 나와야 한다.

### 4.4 실제 APK 회귀 세트

- 직접 분석하는 APK 몇 개를 `--features real-apk` 뒤에 두고 측정한다:
  - 메서드 성공률과 폴백 단계 분포
  - 최대 RSS
  - 처리 시간
- 같은 APK로 jadx와 나란히 비교한다(메모리와 시간 개선 수치는 여기서 처음 확정한다).

---

## 5. 워크스페이스 구조 (초안)

```
redex/
  Cargo.toml              workspace
  GUIDE.md                이 문서
  brand/
    brand.toml            이름·id 등 브랜드 값 (코드 밖 유일한 출처)
  engine/                 라이브러리. 문장 없음, engine::Error만 반환
    build.rs              brand.toml → engine::brand 상수 생성
    src/
      lib.rs              pub mod …; pub use error::{Error, Result};
      brand.rs            include!(concat!(env!("OUT_DIR"), "/brand.rs"))
      error.rs            Error enum (thiserror)
      diag.rs             Diagnostic enum (메서드 단위 경고·폴백)
      zip/                APK/zip 입력, 보안 제한
      dex/                DEX 파싱 (zero-copy, mmap)
      ir/                 Program, MethodBody arena, cfg, ssa, analysis
      types/              클래스 계층(jcst), 격자, 제약 solver, JLS 오버로드 해석
      passes/             명령어 처리, 단순화, 인라인, vars(out-of-SSA)
      structure/          구조화(Ramsey 뼈대 + 정제), try/finally, 폴백
      codegen/            CodeWriter, Java 출력, import/이름 충돌, 메타데이터
      rename/             RenameVisitor 규칙, deobf 별칭
      res/                AXML/ARSC (후순위)
      index/              검색: 무디컴파일 검색 + 코드 저장소 스캔/trigram, 디스크 캐시
      driver/             단계 스케줄링(rayon), 스트리밍 출력, 진단 리포트
      session.rs          입력을 한 번 열어 두고 클래스를 요청마다 씀(앱 층의 공통 입구)
  cli/                    앱 UI 층: clap(jadx 호환 플래그), Error → 사람용 문장
  gui/                    데스크톱 앱(Tauri 2): src/api.rs 명령 → Session, ui/ 패널·명령 등록
  mcp/                    MCP 서버 층(stdio JSON-RPC): 도구 응답 문장은 여기서만
  corpus/                 jadx에서 수확한 테스트
  tools/harvest/          수확용 JVM 스크립트 (redex-ref/jadx에 대해 실행)
```

- `engine`은 처음엔 crate 하나에 모듈로 나눈다. 컴파일 시간이 문제가 되면 내부 crate로 쪼개되, 바깥 경로는 `engine::…` 재export로 유지한다.
- 실행 파일의 배포 이름은 `brand.toml` 값으로 패키징 단계에서 정한다. Cargo 패키지 이름은 `cli`, `gui`, `mcp`로 둔다.
- 앱 층(`gui`, `mcp`)은 CLI를 부르지 않고 `engine::session::Session`을 직접 쓴다. 세션은 작업 스레드 하나가 계획 데이터를 쥐고 타입 있는 요청에 답하므로, 나중에 작업을 다른 프로세스로 옮기거나(믿을 수 없는 입력) 요청 종류(검색, smali, 위치 메타데이터, 동적 분석)를 늘려도 부르는 쪽 모양은 그대로다. 세션의 출력은 같은 옵션의 일괄 실행과 바이트 단위로 같다(`engine/examples/session_diff.rs`로 확인).
- 에이전트 패널(`gui/src/agent.rs`, `gui/ui/panels/agent.js`, 옆 슬롯의 "Agent"): 질문마다 로컬 Claude Code CLI(`claude`, `<제품 id>_AGENT_CLI`로 바꿈)를 print 모드로 띄운다. 도구는 이 앱의 MCP 서버(앱 옆의 `mcp` 바이너리, `<제품 id>_MCP`로 바꿈)가 연 입력을 여는 것뿐이다(`--strict-mcp-config`, 내장 도구 없음 `--tools ""`, `--allowedTools mcp__<제품 id>`). 사용자·프로젝트 설정(훅·지침·명령)은 읽지 않고(`--setting-sources ""`, `--disable-slash-commands`), 사용자 설정 중 로그인·모델 접근에 쓰는 것(`env`, `apiKeyHelper`, `awsAuthRefresh`, `awsCredentialExport`)만 넘긴다. `env`는 프로세스 환경으로, 나머지는 `agent-lists`의 파일(`auth-`로 시작, Unix에서는 0600)로 `--settings`에 넘긴다(비밀값이 명령줄에 실리지 않게). 에이전트용 파일은 실행이 끝나면, 앱이 닫힐 때는 시작 중인 것까지 모두 바로 지우고, 그래도 남은 것(앱이 강제로 끝난 경우)은 앱 시작 때와 질문 때 하루 지난 것을 지운다(다른 앱 인스턴스의 실행 중인 파일은 건드리지 않게). 앱이 닫히기 시작하면 새 파일은 만들지 않는다. `env`의 수는 JavaScript가 쓰는 대로(ECMAScript Number::toString) 넘긴다. 프로세스 환경에 넣을 수 없는 `env` 항목(null, 빈 이름, `=`·NUL)은 뺀다. 앱 전용 폴더(사용자별 앱 데이터 폴더의 `agent`, 서버 목록은 `agent-lists`)에서 돈다. Windows에서는 PATH의 `claude.exe`, 없으면 npm 설치의 `claude.cmd` 옆 `cli.js`를 `node`로 띄운다(배치 파일 인자는 안전하게 넘어가지 않음). 프로세스는 멈춘 채 띄워 Job 객체에 넣은 뒤 풀어(그 전에 띄운 자식이 Job 밖에 남지 않음), 멈출 때와 앱이 닫힐 때 MCP 서버까지 함께 끝낸다. 질문마다 앞의 것보다 큰 번호(시각 기준, 창이 뜰 때 앱이 본 가장 큰 번호 `agent_floor` 위로)를 주고, 멈춤은 "그 번호까지"라서 실행이 자리 잡기 전에 온 멈춤도 사라지지 않는다. 질문은 stdin으로, 대화는 `--resume`으로 잇고, JSON 줄 출력은 앱의 이벤트(`started`·`text`·`tool`·`tool_result`·`done`·`stopped`·`failed`)로 바꿔 창에 보내므로 다른 모델을 붙여도 패널은 그대로다. 한 번에 하나, 새 질문·Stop·New chat·다른 입력은 앞의 것을 멈춘다. 답의 클래스 이름(점으로 이은 전체 이름, 그 앞부분)은 눌러 연다. 시험: `node gui/tests/agent.mjs`, `cargo test -p gui -- --ignored`(실제 CLI 호출 한 번). API 키 방식은 두지 않는다.
- GUI 확장 지점: 패널은 슬롯에 등록하고, 명령은 이름·단축키로 등록하며, 패널끼리는 이벤트로만 이야기한다(`gui/ui/core/registry.js`). 디버깅, 브레이크포인트, 플러그인은 아직 만들지 않는다. 다만 이 등록 방식과 세션 요청 위에 붙도록 둔다.
- Smali 보기(`engine::smali`, `Classes::smali`, `Session::class_smali`): 참조 디컴파일러의 Smali 탭처럼 기본 옵션 baksmali 출력과 바이트 단위로 같다(CRLF 정규화 뒤; 매개변수 레지스터 `pN`, 디버그 정보, 주소 라벨, 접근자 주석·리소스 ID 없음). 파일 하나에 최상위 클래스와 그 안의 중첩 클래스를 깊이 우선으로, 클래스마다 `###### Class <출력 이름> (<입력 이름>)` 줄 뒤에, 둘 사이에 빈 줄. 디스어셈블러가 포기하는 클래스는 참조처럼 그때까지 쓴 글 뒤에 `Error generating smali code: …`. 확인: `engine/tests/smali.rs`(고정 dex 셋: 공유·이름 없는 페이로드, 모르는 opcode, 중복 메서드; `tools/smali/`로 다시 만듦), testapp·github·rapym 전 클래스를 로컬 baksmali 오라클과 비교해 같음. GUI는 탭마다 Java/Smali 전환(아래 단추, Ctrl+Shift+S; 입력에 있는 클래스 타입은 눌러 열림); smali 강조기 시험은 `node gui/tests/smali.mjs`, MCP는 `class_smali`. 클래스 파일에서 읽은 클래스는 smali가 없다.

주요 crate: `memmap2`, `zip`/`rawzip`, `rayon`, `clap`, `insta`, `serde`/`serde_json`, `unicode-ident`, `phf`, `thiserror`, `smallvec`, `bitvec` 또는 `fixedbitset`, (후순위) `prost`.

---

## 6. 로드맵

| 단계 | 내용 | 완료 기준 |
|---|---|---|
| **M0** | 워크스페이스 뼈대(`engine`·`cli`, `brand.toml`→`engine::brand`, `engine::Error`), 코퍼스 수확 스크립트, **측정 하네스와 jadx 기준선** | 코퍼스 700개 저장, `cargo test`가 단언 러너로 돈다. jadx 기준선(0.2 지표 전부)이 `bench/results/`에 저장됐다 |
| **M1** | `engine::dex` 파싱, `Program`, 원시 명령어 출력(= jadx `fallback` 모드) | 코퍼스 전체 dex를 파싱하고 패닉 0. 대형 APK에서 jadx 대비 로드 메모리와 시간을 측정 |
| **M2** | CFG(예외 엣지 포함), 지배자, SSA, 검증기 | 코퍼스 전 메서드에서 `verify_cfg`·`verify_ssa` 통과 |
| **M3** | 타입 추론(원시·참조), 변수 합치기, 기본 코드 생성(`simple` 모드: 라벨과 goto 대신 라벨 블록) | `types`, `variables`, `arith` 카테고리 단언 A 단계 통과율 측정 시작 |
| **M4** | Ramsey 뼈대 구조화와 엣지 대응 검증 | 코드 손실 0(검증기 기준). 출력이 javac로 컴파일된다(C 단계 시작) |
| **M5** | 정제 패스(if/loop/switch/조건/삼항), try 범위 | `conditions`, `loops`, `switches`, `trycatch`에서 jadx 대비 통과율 비교 |
| **M6** | 캐스트와 오버로드(Coerce, JLS resolve), 문자열 연결, 단순화와 인라인 | 오버로드 왕복 검사 0 실패. PR #3015/#3016 유형 테스트 통과 |
| **M7** | 이름 바꾸기와 rename 규칙, import 충돌, `--deobf`, 근거 기반 이름 추론(3.12: 변수 → 필드·메서드 → 라이브러리 식별) | 난독화 실APK 출력이 컴파일된다. 기계적 이름 비율을 jadx와 비교 |
| **M8** | 드라이버 병렬화, 디스크 캐시, 검색(무디컴파일 + trigram) | 실APK에서 jadx 대비 최대 RSS, 시간, 첫 검색 시간 측정 |
| **M9** | finally 재작성, 리소스(매니페스트 → arsc) | `TestTryCatchFinally*` 통과율, 매니페스트 디코딩 일치 |
| 이후 | GUI(별도 결정), Kotlin 메타데이터, 매핑 포맷, JSON 출력, Gradle 내보내기, smali/class 입력 | 필요할 때 |

### 6.1 진행 상황 (2026-11-19)

| 항목 | 상태 | 검증 |
|---|---|---|
| M1 fallback 출력 | 완료 | testapp 전 케이스, Direct APK 실패 0 |
| `simple` 모드(문장 + 라벨 + goto, `new`·`move-result` 합침) | 완료 | testapp `-m simple` |
| 디버그 정보(파라미터·지역변수 이름, 줄 번호) | 완료 | testapp `--no-debug-info`, 제네릭 파라미터 이름 |
| 리소스(매니페스트, arsc → `values*/`, 바이너리 XML, 줄인 경로 복원) | 완료 | testapp `res.apk`, `res-short.apk` (aapt2 출력: 짧은 색, float dimen, gender 한정자, `match_parent`) |
| 악성 입력 방어(zip bomb, 경로 탈출, 바이너리 XML·span 폭탄) | 완료 | testapp `bomb.apk`, 리뷰 재현 입력 |
| 분할 APK(apks/xapk/apkm), aab 코드 | 완료(aab 리소스는 proto라 경고만) | testapp `bundle.apks`, `bundle.xapk`, `bundle-pkg.xapk`, `two-modules.aab` |
| dex v41 컨테이너, 루트 밖 dex(경고) | 완료 | testapp `container-v41.*`, `extra-entries.apk` |
| jar/class 입력 | 완료(바이트코드 목록) | testapp `classes.jar` |
| ProGuard/R8 매핑(이름, 소스 파일, 줄 번호, `residualsignature` — retrace와 같은 해석), `--deobf`(오버라이드 그룹 단위 이름) | 완료 | testapp `obf.apk` 3종 |
| Kotlin 이름(`kotlin.Metadata` 클래스, data class `toString` 필드) | 완료 | testapp `kotlin.apk` |
| 종료 코드(0/1/3), `-q`/`-v`, `--class`, `-j 1` | 완료 | testapp `--class` 3종, `all.apk -j 1` |
| 진행률 표시(터미널일 때만, `--no-progress`) | 완료 | ConPTY에서 Direct APK 실행 |
| smali 입력 | 남음 | |
| M2 CFG(예외 엣지)·지배자(CHK)·pruned SSA·검증기 (`engine::ir`, `--check-ir`) | 완료 | Direct 632,512 / rapym 270,456 / GitHub 463,980 메서드: 잘못된 그래프 0, 검증 실패 0, 미정의 레지스터 읽기 0 (Direct 2.2초, 최대 220MB). SSA 검증은 지배 관계가 아닌 독립 전방 데이터 흐름(예외 엣지는 던지기 전 값)으로 한다 |
| M3 타입 추론(원시 종류·참조 타입)과 변수 합치기 (`engine::types`, `engine::reftypes`, `engine::ir::vars`, `--check-ir`) | 분석 완료. `simple` 모드에 연결(변수 이름·타입 선언, 읽는 자리의 리터럴, phi 복사, goto 대신 라벨 블록·`while (true)` 루프) | APK 6개: 종류 충돌 0, 타입 없는 참조 0~35개, phi 인자 94~99%가 phi와 한 변수(간섭 0; 나머지는 대부분 참조 타입 차이). rapym 스레드 합계 종류 0.8초, 참조 0.7초, 변수 0.3초. `-m simple`: APK 6개 본문 100%가 변수로 쓰임, 99.88~99.93%가 라벨 블록과 루프(나머지는 비가역 그래프, 들여쓰면 클래스 한도를 넘는 본문 등으로 goto; Direct 673개). 시간은 fallback의 2~3배(3회 중 최소: rapym 2.8초, Direct 10.2초; 라벨 블록이 9~12%) |
| M3~M6 구조 복원 Java | M4 일부: `simple` 모드의 try/catch(던지는 문장마다 `try`, 각 `catch`는 예외 변수를 받고 핸들러로 `break`/`continue`; 같은 핸들러의 이웃 `try`는 하나로 합침, 그 사이에 범위 밖에서 던지는 문장이 있으면 합치지 않음; 같은 타입을 두 번 잡으면 catch 하나, 닿지 않는 핸들러 코드는 쓰지 않음). 엣지 대응 검사(`flow::verify`: 블록마다 한 번, 엣지마다 그것을 감싸는 블록의 `break`·루프의 `continue`·인라인 코드로 한 번; 진입 블록이 맨 앞; 실패하면 goto로 두고 `flow_mismatches`로 셈): APK 6개 실패 0(계획 수준의 코드 손실 0; 렌더러의 글 변형과 catch 범위는 testapp으로 확인). 검사 비용은 측정 오차 안(rapym 3회 중 최소 5.46→5.28초). 계획에서 예외 간선을 빼는 변이는 rapym 8,917개를 잡음. 정제 1(`L: { if (c) break L; X }` → `if (!c) { X }`, 블록 안의 `break`가 모두 그 블록 바로 안의 시험일 때 시험마다 한 단계씩 감쌈): rapym `if (…) break L;` 137,113→51,455줄, 라벨 블록 164,466→98,406개, 시간 변화 없음. 정제 2(루프만 담은 블록에서 나가는 `break L`은 `break C`; 루프 첫 문장 `if (c) break C;`는 `while (!c)`; 마지막 `continue C;`는 지움; 쓰이지 않는 루프 라벨은 지움): rapym 라벨 블록 98,406→77,577개, `while (true)` 25,981→16,433개(조건 있는 `while` 9,544개), `continue` 31,008→11,474개, 시간 +1% 이내. javac 컴파일(C 단계)은 JDK가 필요해 남음 | 구조화된 본문 중 goto로 남는 수(try/catch 전 → 후): rapym 216→216, karrot 352→353, blog 298→311, github 114→115. 자기 핸들러로 되던지는 `monitor-exit`(`synchronized` 블록의 해제)이 비가역 그래프를 만들면 그 예외 간선만 빼고 계획하며, 문장에 "catch를 쓰지 않음" 주석을 남김(karrot 112곳). 시간 +0~4%(3회 중 최소: rapym 5.17→5.39초, karrot 13.71→13.75초; 해제 간선 처리 +1~2%) |
| M0 코퍼스(`tools/corpus/harvest.py`, `tools/corpus/run.py`) | 수확 완료(저장소 밖) | 참조 디컴파일러 통합 테스트 파일 635개 중 589개, 테스트 메서드 726개를 Gradle·참조 디컴파일러 실행 없이 수확: Java 테스트는 중첩 타입만 떼어 javac 1.8 `-g` → d8(디슈가링 없음), smali 테스트는 smali로 조립. 테스트 메서드마다 대상 클래스·입력·단언·setup·기대 실패를 따로 기록(`test.json`), 읽지 못한 단언·도우미 메서드 호출이 있으면 `partial`(152개: 한 테스트가 대상을 두 번 고르는 경우 포함). `check()`가 쓰는 단언은 작은 대체 클래스로 컴파일. 건너뛴 46개는 Raung 입력, 이름이 특수한 테스트 등. 러너는 겹치는 출현까지 세고, 주석 제거는 그 체인에만, `noDebugInfo`는 입력을 `-g` 없이 컴파일해서, `enableDeobfuscation`은 참조와 같은 길이(2~64)의 `--deobf`로 따르고 그 밖의 setup이 필요한 52개는 따로 센다. A 단계 `-m simple` 기준선 57/595(9.58%): 단언이 변수 이름·짧은 타입 이름 등 참조 출력 형식을 기대하므로 낮다 |
| M4 C 단계(javac 재컴파일, `tools/javac_check.py`) | 시작 | rapym `-m simple` 출력 파일 중 javac 오류 없는 비율 37.90%→85.25%(31,736개), 오류 232,187→38,253개. 고친 규칙: 본문 끝 `return;` 제거(초기화 블록에는 둘 수 없음), 자기 클래스 static 필드는 이름만으로 대입(`final`은 그 방법뿐, 가리는 변수·파라미터가 있으면 클래스 이름 유지), `fill-array-data`는 바로 앞 `new`와 합쳐 `new T[]{…}`(아니면 `System.arraycopy`), 같은 파라미터 타입으로 위임만 하는 synthetic 브리지는 생략(rapym 3,879개; 파라미터 타입이 다른 브리지도 클래스 선언에 타입 인자가 있는 상위 타입이 출력되고 부르는 메서드를 그 클래스가 선언하며 그 메서드가 시그니처대로(또는 시그니처 없이) 쓰이면 컴파일러가 다시 만들므로 생략하고, 아니면 제네릭 시그니처를 대신하므로 남김 — name clash 7,634→3,041, override 아님 6,941→3,453; 브리지가 대신하는 메서드를 선언한 상위 타입이 모두 타입 인자로 쓰인 상위 타입이거나 그 위여야 함; 남는 브리지(Kotlin 람다의 `invoke(x); return Unit.INSTANCE;` 등)가 타입 인자로 쓰인 상위 타입을 거쳐 재정의하면 그 상위 타입은 원시 형으로 씀(`implements Function1`: Java에서 지운 형이 같은데 서로 재정의하지 않는 충돌을 없앰; 조상을 공유하는 상위 타입들은 함께 원시 형(`extends Lambda implements Function1`); 단 그 묶음에 제네릭 시그니처를 가진 메서드가 거쳐 재정의하는 것이나 타입 인자 없이 쓰인 것(물려받는 인자가 고정됨)이 있으면, 또는 끝내 충돌하는 브리지가 남으면 선언대로; rapym 컴파일 85.56%→89.73%, 오류 36,899→28,705; 한계: 원시 `Comparable`을 구현한 `UInt`는 `T extends Comparable<? super T>` 형 인자로 못 써 `URangesKt` 1개가 새로 실패, 대신 `UInt`·`ULong`·`UByte`·`UShort`가 컴파일됨)), 앱 어노테이션 형의 `@Target`이 받지 않는 자리(클래스·필드·생성자·메서드·파라미터; `TYPE_USE`는 받음)의 어노테이션은 주석으로(Kotlin `PROPERTY` 전용 어노테이션은 Java `@Target({})`이라 어디에도 못 붙음: expo `@Field` 등, rapym 89.73%→89.86%, 오류 28,705→28,493), `cmp`류는 정확한 식(`Long.compare`, NaN 방향을 지킨 삼항식), 표준이 아닌 NaN 비트는 `Float.intBitsToFloat(…)`(상수 자리는 `Float.NaN`에 비트 주석), 생성자의 첫 문장이 `super(…)`/`this(…)`면 선언을 그 뒤로(오류 17,319→11,867: 첫 문장이 라벨 블록을 여는 줄 안에 있으면 꺼내서. 남은 것 대부분은 `this.x = 인자;` 저장이나 인자 검사 같은 문장이 앞에 있는 경우로, 컴파일러가 일부러 앞에 둔 것이라 옮기면 의미가 바뀔 수 있어 두며 Java 25(JEP 513)에서는 합법), dex 값도 없고 `<clinit>`도 대입하지 않는 final static 필드에 기본값 초기자(`$stable` 등, 파일 478개), int 변수나 파라미터가 byte·short·char 자리(배열·필드 저장, 반환, 호출 인자)로 가면 캐스트(저장은 캐스트처럼 잘리고 반환·인자는 검증기가 범위를 보장; 호출 인자의 리터럴도 캐스트; 손실 변환 오류 약 6,600→7; 범위 밖 리터럴도 캐스트), `<clinit>`이 대입하는 final static에 뒤쪽 값 때문에 들어간 기본값 초기자는 빼서(final 대입 오류 약 2,350→48), boolean과 int가 만나는 연산에서 boolean `&`·`|`·`^`의 리터럴 0/1은 `false`/`true`로, int 결과의 boolean 피연산자는 `(b ? 1 : 0)`으로(연산자 타입 오류 1,174→103), `<clinit>`이 상수마다 `new E("이름", 순번, 리터럴…)`을 그 필드에 넣는 enum은 상수 목록 `A(…), B;`로 쓰고 생성자는 이름·순번 없이(`super(이름, 순번)`은 빼고 `this(…)`는 두 인자를 떼고), 컴파일러가 다시 만드는 `values()`·`valueOf(String)`·상수 배열과 그것을 만드는 메서드는 생략하며 그 배열을 다시 읽는 곳은 `values()`로(rapym 628개, enum 오류가 있는 파일 1,292→114; 난독화 빌드가 상수 필드만 바꾼 enum은 상수를 만들 때 쓴 이름으로 필드를 다시 이름 짓고(이름마다 한 번, 올바른 식별자일 때, 분기 없는 `<clinit>`에서, mapping 파일이 그 필드를 부르지 않을 때) 참조도 따라감, "enum classes may not be instantiated" 3,385→1,470; 상수 본문은 하위 클래스의 생성자가 enum 생성자로 넘기기만 하면(null 마커 인자를 받는 synthetic 생성자를 거쳐도) `A(…) { 멤버 }`로 쓰고 그 안에서 자기 클래스 이름은 enum 이름으로 쓰며, 자기 클래스를 만들거나 검사하는 명령이 있거나 다른 클래스가 본문 클래스를 이름으로 쓰면 둠; 다른 클래스가 상수에 대입하거나 상수 배열을 쓰면 둠; float·double 인자도; 건너뛴 명령이 쓴 레지스터를 뒤에서 읽거나 다른 메서드가 상수 배열을 쓰면 두고, 참조형 `null` 인자는 매개변수 타입으로 캐스트, 열린 생성자는 `public`/`protected` 없이; 남은 것은 계산한 값을 인자로 받는 상수 33개 파일, d8 디버그 빌드의 이중 마커 생성자), 바깥 인스턴스를 synthetic 필드 하나에 첫 문장 전에 저장하고(또는 `this(…)`로 넘기고) `this`에서만 읽는 중첩 클래스는 Java의 내부 클래스로(필드·파라미터 없이 `Outer.this`로 읽고 `x.new Inner(…)`로 만들며, 같은 바깥의 내부 클래스를 상속하면 `super(…)`에 자기 바깥 인스턴스를 넘기는 호출에서 그 인자를 뺌(다른 인스턴스를 넘기면 `x.super(…)`); 그 파라미터에 다른 값도 담기면 따로 변수를 둠; 제네릭 클래스는 `<>`; static 표시가 있어도 바깥 인스턴스를 가지면 내부 클래스로; 다른 클래스가 그 필드를 쓰거나 하위 클래스 이름으로 읽거나, null 바깥 인스턴스로 만들면 둠. `this$0` 이중 대입 오류 3,213→1,238, `super()` 앞 문장 11,332→9,888). 남은 큰 원인: 제네릭 타입 불일치 18,418, 생성자 `super()`/`this()` 앞 문장(인자를 계산하는 변수만 앞에 있으면 각 값을 읽는 자리에 써서 호출을 맨 앞으로: 각 변수는 한 번만 읽히고 호출 뒤에는 안 읽히며, 계산 순서가 그대로일 때만(리터럴, 이름, 클래스 리터럴, 크기가 리터럴인 배열만은 움직여도 됨), 값을 읽는 쪽이 그 자리 앞에서 아무것도 계산하지 않을 때만(끝난 호출, 필드 읽기, 배열 원소, 이미 피연산자가 끝난 캐스트나 `/`·`%`, 조건 연산이 있으면 안 됨; 열린 호출과 `new T(`는 인자 뒤에 실행되므로 됨, `new`는 클래스 초기화 순서만 `new A(new B())`를 javac가 컴파일하는 순서로 바뀜), 람다가 없을 때만; super 앞 문장 9,888→8,085, this 앞 2,380→1,760; 나머지는 저장이나 검사처럼 위 설명대로 둠). finally처럼 catch가 예외를 변수에 옮겨 블록을 나간 뒤 그 변수를 던지면, 뒤의 문장들을 catch 안으로 옮겨 잡은 예외 자체를 던져 javac가 정확한 재throw로 보게 함(Throwable 미보고 5,447→4,389; `synchronized` 해제 반복은 남음). 두 변경을 합쳐 컴파일되는 파일 64.58%→67.08%. 잠금을 잡고 catch-all이 놓고 다시 던지는 영역은 `synchronized (x) { ... }`로 씀(라벨 블록이 정상 종료할 수 없고, 영역을 나가는 catch는 모두 `t = e; break L;`, 뒤는 해제와 `throw t;`(또는 해제 반복)뿐, 마지막 최상위 해제 뒤 문장은 블록 뒤로, 다른 해제 뒤에는 변수나 리터럴의 return, 변수의 throw, 다른 라벨로의 break/continue만, 블록을 나가는 모든 길 바로 앞에 해제가 있을 때만, x는 본문이 다시 대입하지 않는 변수나 `this`나 클래스 리터럴; 잠금 함수 미정의 9,912→3,964, Throwable 미보고 4,389→2,321, 컴파일되는 파일 67.08%→67.71%). 상위 클래스가 `Object`인 생성자에서 본문 바로 안의 `super();` 하나가 다른 문장 뒤에 있으면 맨 앞으로 옮김(`Object` 생성자는 아무것도 하지 않아 차이를 볼 수 없음; 그 클래스나 그 아래 앱 클래스가 `finalize()`를 선언하면 옮기지 않음(HotSpot은 그 호출이 끝날 때 finalizer에 등록하고 앞 문장이 던질 수 있음); d8가 바깥 인스턴스 필드 대입을 그 앞에 둠; 이미 대입되었을 수 있음 17,964→10,520, super 위치 9,860→6,594, 컴파일되는 파일 67.71%→70.57%). 상위 생성자 사슬이 `Object`까지 `this`를 내보내지 않으면(각 생성자가 `this`로 자기 필드 읽기·쓰기와 생성자 호출 한 번만 함, dex에서 판정) 그 앞의 `this.f = 값;`(지역 변수나 리터럴)만 있을 때 `super(...)`(인자도 지역 변수나 리터럴)를 맨 앞으로 옮김(`this(...)`는 같은 클래스 생성자가 같은 필드를 읽거나 쓸 수 있어 옮기지 않음, 그 클래스나 위아래 앱 클래스가 `finalize()`를 선언해도 옮기지 않음)(Kotlin 람다의 캡처 필드; 이미 대입되었을 수 있음 10,520→3,013, super 위치 6,594→3,816, 컴파일되는 파일 70.57%→71.17%). Kotlin 기본 인자(`rT = vM & K; if (rT != 0) { vN = X; }`, X는 리터럴이나 어디서도 바뀌지 않는 이름, K는 숫자, vN은 호출만 읽고 vM은 어떤 대입으로도 바뀌지 않음)는 호출 인자에서 `(vM & K) != 0 ? X : vN`으로 고르고, 읽히지 않는 `this`나 이름의 복사본은 지움(this 위치 1,765→998, 컴파일되는 파일 71.17%→72.09%). finally 형태에서 같은 변수에 담고 같은 라벨로 나가는 catch가 여럿이면(8개까지) 뒤 문장(40줄까지)을 각 catch에 복사해 그 예외를 다시 던짐(javac가 finally를 복사하는 방식; Throwable 미보고 2,321→1,879, 컴파일되는 파일 72.09%→72.34%). 생성자 호출 앞의 값을 쓰지 않는 호출 문장(Kotlin 널 검사 등, 매개변수와 리터럴만 읽음)은 클래스의 `private static` 메서드 `$prologue$N`으로 옮기고, 호출이 처음 매개변수를 읽는 자리(그 앞에 계산 없음)에서 그 메서드가 그 매개변수를 받아 문장을 실행한 뒤 돌려줌: 실행 순서가 그대로이고, 다른 점은 널 검사 예외 메시지의 메서드 이름뿐(jadx는 호출을 맨 앞으로 옮기고 "의미가 바뀔 수 있음" 경고만 남김, `PrepareForCodeGen.java:257-293`; 이슈 #2760, #2761~#2766). 형식 변수가 든 타입이나 `throws`는 정적 메서드가 쓸 수 없어 제외(패키지 없는 이름은 형식 변수일 수 있어 제외). 그 자리 앞에는 호출 머리, 캐스트 클래스, 리터럴(문자열·문자, 이스케이프 포함), 연산자만(필드 읽기 없음). 옮기는 문장은 머리줄에 없는 숨은 매개변수(바깥 인스턴스, enum 이름·순서)를 읽지 않음. 매개변수 이름과 타입은 머리줄에 선언된 대로(숨은 바깥 인스턴스, enum 이름·순서 제외). 내부·지역·익명 클래스의 static 메서드는 Java 16 이상 전제. 상위 생성자를 앞으로 옮길 때는 호출 앞에서 쓰는 필드가 자기 클래스가 선언한 것이어야 함(상속 필드는 상위 생성자가 읽거나 덮어쓸 수 있음; 참조에 적힌 클래스가 아니라 클래스의 필드 목록으로 판정, 컴파일러는 상속 필드도 하위 클래스 이름으로 참조함). Kotlin 기본 인자의 마스크와 이름인 기본값은 생성자 매개변수나 임시 변수만. super 위치 3,816→1,200, this 위치 998→822, 컴파일되는 파일 72.34%→73.31%). enum 상수를 만든 레지스터를 상수 뒤(`static` 블록)에서 다시 읽으면 그 상수 필드 읽기로 씀(Java는 상수를 static 블록보다 먼저 만듦; 본문 있는 상수의 레지스터는 제외, 변수가 본문 클래스 타입이 됨; jadx `EnumVisitor.processConstructorInsn`(EnumVisitor.java:265-276)도 생성자 결과가 다른 곳에서 쓰이면 `new`를 상수 필드 읽기(SGET)로 바꿈; jadx는 본문 상수에도 하지만 redex는 그 레지스터를 거부(변수 타입이 본문 클래스가 됨); 73.31%→73.32%). 생성자 호출에 접히지 못한 `new`(사이에 제어 흐름이 합쳐지거나 try 경계가 있어 `X = new T(); /* not initialized */` … `X.<init>(args);`로 남은 것)는 호출 자리에서 `X = new T(args);`(바깥 인스턴스가 있는 내부 클래스는 `outer.new T(args)`)로 쓰고 `new`는 지움: 생성자 전에는 객체를 복사밖에 못 함. `X`는 그 `new`의 변수이거나 복사의 사슬(최대 4단계, 각 복사본은 다음 복사만 읽음; 복사도 지움). 변수마다 `new` 하나와 호출 하나, 사이에서 읽지 않을 때만. 할당(과 그것이 일으키는 클래스 초기화)은 사이의 문장들 뒤로 가고 try 경계도 넘음: 할당 자체가 던지는 Error(메모리 부족, 초기화 실패)를 받는 handler가 바뀔 수 있으나 jadx도 같고, 거부하면 컴파일되던 8개 파일을 잃음. 같은 호출 문장 텍스트가 두 번 기록되면 둘 다 쓰지 않음(jadx `ConstructorVisitor.processInvoke`와 `removeAssignChain`이 같은 일을 함; `<init>` 줄 오류 1,415→155, 73.32%→74.14%). 생성자 매개변수의 제네릭 시그니처가 자기 클래스로 한정된 와일드카드(`C<? super Self>`, Kotlin이 코루틴 상태 클래스에 씀)를 담으면 서술자 타입(raw)으로 씀: 그 값을 `C<Object>`를 받는 상위 생성자에 넘기고 호출하는 쪽은 `C<? super Unit>`을 넘기므로 제네릭 그대로는 양쪽 다 컴파일 안 됨(jadx도 시그니처를 그대로 써서 같은 문제가 있음); 시그니처는 Note 주석으로 남음; 같은 매개변수 수의 생성자가 하나일 때만(raw 타입이면 호출이 두 생성자에 맞아 모호해질 수 있음), 배열 안도 봄(`Continuation<CAP#1>` 오류 1,479→94, 74.14%→75.30%). Kotlin 기본 인자는 `if` 안 주석을 건너뛰고, 그 매개변수를 호출이 읽는 복사본(`rC = vN;`)으로 받아도 접고, 기본값이 계산하는 식(호출, 연산자, 필드 읽기)이면 그 계산을 호출 인자 안으로 옮김: 첫 그룹부터 호출까지 복사와 주석 말고는 아무것도 실행되지 않고, 다른 인자가 모두 단순한 값이며, 그룹의 매개변수가 그룹 순서대로 각각 한 번 온전한 인자로 읽힐 때만(실행 순서 그대로); 아니면 계산하는 그룹만 남기고 나머지를 접음(this 위치 821(75.30% 시점)→665, 75.30%→75.54%); 사이의 복사와 다른 인자는 레지스터와 리터럴만(필드는 계산이 바꿀 수 있음), 기본값 안에 대입(`=`, `op=`, `++`, `--`)이 있으면 두며, `?:`의 타입은 Kotlin이 양쪽을 같게 박싱한다는 전제; `$`로 시작하는 필드도 값이 아님, `<<=`·`>>=`·`>>>=`도 대입; `if` 안에서 값이 한 번만 읽히는 임시 변수를 거쳐(캐스트 하나 허용, `rU = Y; vN = (C) rU;`) 오면 `(C) Y`로 접고(Y가 이름이 아니면 `(C) (Y)`: 캐스트가 연산자보다 먼저 묶여 `(double) v5 / 2`는 다른 값) 계산하는 값으로 봄; 매개변수 복사본이 그룹 바로 뒤가 아니라 호출 앞 어디에 있어도 따라감; 생성자 호출 위치 오류 1,850→1,731, 77.86%→77.96%). 제네릭 반환 타입이 형식 변수(또는 그 배열)인 메서드에서 지운 타입으로 선언된 지역 변수를 `return x;`하면 `return (T) x;`로 씀: 검사 안 하는 캐스트로 컴파일러가 생략한 것(jadx `FixTypesVisitor.tryInsertVarCast`가 형식 변수를 담은 사용처 타입과 변수 타입이 다르면 대입이나 사용처에 캐스트를 넣는 것과 같음; 원시형, 같은 타입, 매개변수, 식은 그대로; "Object cannot be converted to" 3,992→1,971, 75.54%→76.88%; 블록 안이나 초기값 있는 선언, catch 변수는 아직 안 봄). 와일드카드 타입 인자가 있는 매개변수(`Function1<? super T, Unit>`)에 메서드를 부르는 문장은, 그 문장이 호출뿐이거나 값을 임시 변수(지운 타입)에 담을 때만 raw 타입으로 부름(`rN = ((Function1) v1).invoke(r2);`): 본문 지역 변수는 지운 타입이라 캡처된 와일드카드에 넘길 수 없고, raw 호출이 명령이 하는 그대로임; 값을 제네릭 매개변수에 담거나 반환하면 raw의 지운 반환형이 맞지 않아 둠(jadx는 사용처에 형식 변수 캐스트를 넣지만 `? super` 캡처에는 맞는 타입이 없음; 1,971→1,131, 76.88%→77.11%). 시그니처가 상위 클래스를 타입 인자 없이 쓰는데 그 클래스가 제네릭이면(Kotlin `extends Lambda implements Function0<X>`), 상위 클래스가 닿는 상위 타입과 클래스가 타입 인자와 함께 나열한 인터페이스가 닿는 상위 타입 중 같은 것(`Function<R>`와 `Function<X>`)에서 각 형식 매개변수를 찾아 `Lambda<X>`로 씀: raw 상위 클래스가 그 상위 타입을 두 인자로 상속하게 만들어 Java가 거부함(jadx도 시그니처 그대로 raw로 씀). 상한 없는 형식 매개변수만, 각각 한 번 같은 값으로 찾을 때만, 인터페이스끼리 같은 상위 타입을 다른 인자로 닿으면 둠, 와일드카드 인자는 따라가지 않음(8단계, 64개까지); 찾은 타입이 범위 밖 형식 변수를 담는 등 맞지 않으면 raw로 두고 나머지 시그니처는 유지, 제네릭 바깥 클래스의 멤버 클래스는 바깥 타입에도 인자가 필요해 두며, 인자를 준 상위 클래스는 브리지 판단에서도 제네릭으로 봄(javac가 그 브리지를 다시 만들므로 남기면 중복); 중간이 raw인 상위 클래스 사슬의 메서드도 생략되는 한계는 인터페이스 쪽과 같음; "cannot be inherited with different arguments" 파일 426→130 정도, 77.11%→77.86%. 같은 방식으로 인스턴스 메서드에서 `java.lang.Object`로 선언된 지역 변수·매개변수를 자기 클래스 메서드에 그대로 넘기거나(`this.m(…)` 문장 전체, 값을 대입하거나 반환해도 됨) 필드에 넣으면(`this.f = x;`), 그 자리 타입이 클래스 형식 변수일 때 `(K) x`로 씀(jadx `insertUseCasts`). 매개변수는 자기 클래스 형식 변수 중 상한이 `Object` 하나뿐인 것만(다른 상한이나 교차 상한 `Object & Comparable`이면 캐스트가 상속된 같은 이름 메서드를 고를 수 있음), 이름·인자 수가 같은 메서드가 둘이면(static 포함) 안 함; `this.f = this.m(x);`처럼 필드 대입 안의 호출은 아직 안 봄, 필드는 형식 변수로 쓰이는 것만(범위 밖 변수면 `Object`로 쓰임), 메서드 자신의 같은 이름 형식 변수가 가리면 안 함("Object cannot be converted to" 1,131→811, 77.96%→78.08%). 선언하지 않은 검사 예외를 던지는 `throw x;`와 `throw new T(…);`(Kotlin은 예외를 검사하지 않음)는 `throw $sneakyThrow(x);`로 쓰고, 클래스에 `private static <X extends Throwable> RuntimeException $sneakyThrow(Throwable v0) throws X { throw (X) v0; }`를 한 번 둠: Java가 `throws`에만 쓰인 형식 변수를 `RuntimeException`으로 추론해 검사를 피하고 같은 객체를 그대로 던짐. jadx는 `MethodThrowsVisitor`로 메서드에 `throws`를 붙이고 호출을 따라 퍼뜨리는데, 붙이기만 하면 호출하는 쪽이 깨지고(9fe9103 직전 측정: 새로 실패 589개, 78.08%에서 76.47%로 떨어짐; 이 방식은 79.01%), 다른 메서드를 재정의하는 메서드는 붙일 수도 없어서 이 방식을 씀. 검사 예외 판정은 플랫폼·앱 계층(`RuntimeException`·`Error` 아래가 아닌 `Throwable`; 중첩·이름 바뀐 클래스는 원래 이름으로 찾음, 계층을 모르는 타입은 그대로), 선언된 `throws` 클래스나 그 하위 타입이면 그대로(계층을 모르는 선언 클래스는 덮는다고 봄, 형식 변수 `throws T`는 덮지 않음), catch 매개변수 다시 던지기는 그대로(Java가 정밀하게 다시 던짐), `try` 본문 안은 둘러싼 모든 `catch`가 비검사·`Exception`·`Throwable`만 잡을 때만(다른 검사 타입을 잡으면 그 `catch`가 잡을 것이 없어짐), 클래스나 그 상위 타입(인터페이스 포함)에 같은 이름 메서드가 있거나, 앱도 플랫폼도 모르는 상위 타입이 있거나, enum 상수 본문이면 안 함("unreported exception" 5,737→3,404, 78.08%→79.15%). 와일드카드 인자 타입 매개변수(`Function0<? extends X>`)를 다른 매개변수화 자리(필드 대입, `return`, 문장 전체인 호출의 인자)에 넘기면 raw 타입으로 캐스트함(`(kotlin.jvm.functions.Function0) v1`): 캡처 타입은 Kotlin 변성이 허용한 대입을 받지 못함. 호출 인자는 명령이 부르는 메서드(생성자는 그 클래스까지 맞춤)의 그 매개변수 타입으로 캐스트해 Java가 같은 메서드를 고르게 하고, 그런 인자가 하나일 때만(둘 이상 바꾸면 오버로드가 모호해져 새로 실패 1개), 값을 받는 임시 변수가 `Object`나 그 메서드의 반환 타입으로 선언됐을 때만 바꿈(unchecked 호출은 반환 타입이 지워짐, JLS 15.12.2.6). "CAP#" 오류 9,045→632, 79.15%→80.68%. 인터페이스의 `static {}` 블록(Java가 허용하지 않음)은 그대로 중첩 클래스 `$Init`으로 옮기고, 블록이 대입하는 필드는 `T f = $Init.f;`로 초기화함(jadx는 값이 한 식으로 접힌 대입만 필드 선언으로 옮기는데, simple 모드는 임시 변수를 남기므로 블록째 옮김). 블록이 인터페이스 자기 메서드를 부르면 옮기지 않음(그 메서드가 읽는 인터페이스 필드는 블록이 다 돌아야 값을 받음); 다른 클래스를 거쳐 인터페이스 필드를 읽는 경우는 남은 한계. 80.68%→81.31%. 검사 예외 타입을 잡는 `catch`의 `try`는 그 타입마다 `if (false) throw (T) null;`로 시작함: Java는 `try`가 그 예외를 던질 수 있어야 `catch`를 허용하는데(JLS 11.2.3), 검사하지 않는 컴파일러가 나눈 범위나 아무것도 선언하지 않은 호출은 그렇지 않음. 상수 `false` 아래 `throw`는 Java가 셈에 넣고 실행하지 않으며 바이트코드도 남기지 않음("is never thrown" 오류 4,474→26, 81.31%→82.10%). catch가 자기 매개변수를 다시 던지면 그 절의 타입은 넣지 않음(Java의 정밀 재던지기는 `try`가 던지는 것을 던지므로, 넣으면 그것도 던짐). 지역·익명 클래스는 메서드 밖(멤버 클래스)에 쓰므로 둘러싼 메서드의 타입 변수가 보이지 않음: simple 모드는 그 변수를 지워 씀. 필드와 생성자에서는 그 변수가 들어간 매개변수화 타입을 raw로(바깥 메서드가 자기 변수로 매개변수화한 값을 넘길 수 있게), 메서드와 클래스의 상위 타입에서는 변수만 경계 타입으로 바꿈(재정의하는 메서드와 상속하는 인터페이스가 서로 맞게). 자기 타입 변수가 같은 이름이면 그것이 가림. 모두 경계 타입으로 바꾸면 새로 실패 6개, 모두 raw면 +99개. 82.10%→82.56%. 타입 인자 없이 쓴 상위 클래스에 찾아 주는 인자도 같은 규칙으로 지움(`Lambda<R>` → `Lambda<Object>`, 82.62%). 경계가 같은 메서드의 다른 타입 변수이면(`R extends T`) 그 변수의 지운 타입(클래스나 바깥 메서드의 변수가 경계면 `Object`). 남은 범위: 메서드는 경계 타입으로 쓰므로 바깥 메서드가 지역 클래스 메서드에 `List<R>`를 넘기면 불변성 오류. jadx는 같은 처리기의 블록을 지배 블록부터 한 `try` 영역으로 감싸 범위를 넓힘. 남은 것: 문장 전체인 unchecked 호출은 `throws` 타입 변수도 지워짐(rapym 오류 종류 비교에서 새 오류 없음). 선언하지 않은 검사 예외를 선언한 메서드를 부르는 문장은 `try { 문장 } catch (java.lang.Throwable $e) { throw $sneakyThrow($e); }`로 감쌈: 같은 객체를 그대로 던지고, 지역 변수는 머리에 선언되어 있어 범위가 바뀌지 않으며, catch가 늘 던지므로 대입도 그대로 확정됨. 부르는 메서드의 `throws`는 앱의 `dalvik.annotation.Throws`와 플랫폼 `core.jcst`에서 읽고(jadx `MethodThrowsVisitor`와 같은 자료), 참조한 클래스의 상위 클래스 사슬에서 처음 선언한 메서드가 추상이 아니면 그것, 아니면 사슬과 인터페이스의 추상 선언이 모두 허용하는 것만(Java의 상속 메서드 규칙). 타입 변수 `throws X`는 지운 타입으로 봄: raw 수신자면 javac도 지운 타입을 세고, `Throwable`로 감싸는 것은 해가 없음("모름"으로 두면 새로 실패 1개). 자기 매개변수를 다시 던지는 catch가 있는 `try` 본문 안은 감싸지 않음(그 try가 던지던 것이 없어져 정밀 재던지기 타입이 바뀜; 모든 try 본문을 건너뛰면 +323개, 이 규칙으로 +341개). 생성자 첫 문장 `super(…)`/`this(…)`는 감쌀 수 없어 둠(생성자는 상속되지 않아 자기 클래스의 선언만 봄; 늦게 접히는 `X.<init>(…)` 문장도 아직 둠). `static {}` 블록도 같음(초기화 블록은 검사 예외를 던질 수 없음; 인터페이스 블록은 `$sneakyThrow` 호출이 있어도 `$Init`으로 옮김, 필드를 읽지 않음). 82.62%→83.69%. boolean 변수를 int·byte·short·char 자리(호출 인자, 필드와 int·byte·short·char·boolean 배열 저장, 반환)에 쓰면 `(x ? 1 : 0)`(좁은 타입은 캐스트), 정수 변수를 boolean 자리에 쓰면 `x != 0`: 명령은 둘을 같은 32비트 값으로 다루고 `false`는 0. boolean 필드·배열 원소는 저장한 값의 하위 8비트만 남기므로(ART) 그 자리는 `(x & 0xff) != 0`. 리터럴(`0`, `false`)은 쓰는 자리 타입대로 이미 씀. jadx는 타입 추론에서 boolean을 따로 잡아 같은 캐스트를 넣음. 83.69%→83.99%; 저장 자리 8비트 규칙과 int·boolean 배열 저장을 더해 84.00%. 상위 생성자 사슬의 각 생성자가 `this`를 내보내지 않을 뿐 아니라 레지스터 이동, 숫자·문자열 상수, `this`의 필드 읽기·쓰기, 생성자 호출, `return`만 하면(pure: 정적 필드·다른 객체·호출·예외 없음, dex에서 판정) `this.f = 값;` 말고도 `this`(`super`)를 쓰지 않고 본문을 나가지 않는(return·throw·break·continue 없음) 본문 바로 안의 한 줄 문장(Kotlin 널 검사, 임시 변수 대입 등)도 `super(…)` 뒤로 보냄: 그런 상위 생성자는 그 문장이 하는 일을 볼 수 없고 문장도 상위 생성자가 하는 일을 볼 수 없으며, 상위 생성자는 던지지 않아 예외 순서도 같음(`this`만 내보내지 않는 생성자는 정적 필드를 바꾸거나 넘긴 객체를 읽거나 던질 수 있어 앞의 `this.f` 규칙만; 그것까지 넓히면 새로 컴파일 197개 중 33개가 의미를 바꿀 수 있는 경우). 호출이 넘기는 변수에 대입하는 문장, 블록, `}`로 시작하는 줄(`} while (…);`)이 있으면 둠; `this(…)`는 같은 클래스 생성자가 무엇을 하는지 몰라 둠(jadx는 모든 경우에 호출을 앞으로 옮기고 경고만 남김). goto도 나가는 문장으로 봄. 새로 컴파일 164개, 84.00%→84.51%. 그래도 앞에 남는 문장(Kotlin 예외 메시지 만들기, 기본 인자 생성자의 라벨 블록 등)이 호출 인자를 계산하면, 인자마다 그 인자를 계산하는 문장 묶음(본문 바로 안의 한 줄 문장이나 블록; 값을 내지 않는 문장은 다음 묶음에, 마지막 것 뒤의 것은 마지막 묶음에)을 정적 메서드 `$prologue$N`으로 옮겨 인자 자리에서 부름(`argument_prologues`): 묶음이 인자 순서대로 이어지고 다른 인자는 아무것도 계산하지 않을 때(매개변수, 리터럴, 던지지 않는 연산자)만이라 문장은 원래 순서대로 호출 전에 돌고 예외도 같음. 묶음의 변수와 묶음이 바꾸는 매개변수는 다른 곳에서 읽히지 않고, 묶음은 `this`·`super`·숨은 매개변수를 쓰지 않으며 `return`·`goto`로 본문을 나가지 않음(`throw`는 헬퍼가 같은 예외를 던지므로 둠); 인자는 묶음이 정하는 변수 하나. 읽히지 않는 `rN = this;`는 빼고, 호출 전에 바뀌지 않는 같은 타입 매개변수의 복사 `rN = vM;`가 호출에서 한 번만 읽히면 그 자리에 씀(jadx는 호출을 앞으로 옮기고 경고). 헬퍼도 메서드 본문처럼 검사 예외 감싸기와 `catchable`을 거침(raw 수신자 처리는 거치지 않음: 그 처리를 헬퍼를 떼기 전으로 옮기면 다른 규칙이 받던 89개가 새로 실패). 새로 컴파일 233개, 84.51%→85.25%. 남은 것은 상위 클래스가 그 인터페이스를 raw로 구현하는 경우(`FunctionReference implements FunctionBase`)와 시그니처 없이 raw 인터페이스를 쓰는 하위 클래스, 계산한 인자를 받는 enum 상수, `monitor-enter/exit`(synchronized 복원), 검사 타입을 잡는 `try` 본문 안의 검사 예외 던지기 |
| M6 넣기(`-m restructure`: simple 모드 + 한 번 읽는 값을 읽는 자리에; `Typed::inline_plan`, `simple::inline_lines`) | 시작 | 규칙(참조 디컴파일러 `CodeShrinkVisitor`): 같은 블록에서 한 번 읽히고 phi에 안 들어가며 이름이 없는(`rN`) 혼자 쓰는 변수의 값만. 읽는 명령어의 피연산자를 Java 평가 순서(필드·원소 쓰기는 객체·배열·인덱스 다음 값)로 놓고 뒤에서부터 보며, 그 값과 읽는 명령어 사이의 모든 명령어(이미 넣은 것 제외)가 그 값이 읽는 변수를 쓰지 않고, 던지거나 바꾸는 것끼리는 자리를 바꾸지 않을 때만(`canMove`). 식의 타입(호출 반환, 필드, 원소, 연산)이 변수의 선언 타입과 같을 때만(오버로드 유지). 제네릭 서명 멤버의 값과 그 멤버에 넘기는 값, 멤버(호출·필드·원소)에서 읽은 값 중 타입 변수가 지워지는 타입(`Object`·`Enum`·`Comparable`·`Number`, 그 배열)인 값을 호출(수신자 포함)이나 `==`/`!=`·`instanceof`에(라이브러리 제네릭이 오버로드나 비교 가능성을 바꿀 수 있음), `invoke-polymorphic`에 넣는 값, 제네릭 반환·`check-cast`로 가는 참조 값, `throw`하는 값, 생성자 호출(`super`/`this`)과 그 앞은 넣지 않음. 검사 예외를 던지는 문장은 분기 시험에 넣지 않음. 넣은 본문이 블록으로 안 되면 넣기 전으로 씀. rapym javac 85.25%→85.32%(27,054→27,076개, simple 대비 새로 실패 1). 코퍼스 61→65/595. simple 출력은 그대로(오류 38,253개 같음) | testapp `-m restructure smali`(`Inl`), 단위 테스트 `inlined_values`. 변이 잡힘: movable·한 번 읽힘·변수 쓰기·border·사이 범위·쓰기 순서·Object 인자·chain·throw·primary. 살아남음: 같은 try(블록이 try 경계에서 나뉘어 같은 블록 안 명령어는 범위가 같음; 방어로 둠), 넓은 값 두 칸 돌리기를 한 칸으로(상위 레지스터 값은 변수가 없어 넣히지 않으므로 넣는 순서가 같은 동등 변이) |
| M6 이름(`-m restructure`: 변수 이름 짓기; `Typed::debug_names`, `simple::rename_vars`, `name_for_type`, `name_for_call`) | 시작 | 규칙(참조 디컴파일러 `ApplyVariableNames`·`NameGen`): 지역 변수 표가 있는 값은 그 이름(타입이 변수 타입과 같을 때만; 범위는 시작부터 끝 주소 앞까지, 같은 레지스터에 다음 지역 변수가 시작되면 그 앞까지, restart는 그 레지스터에서 마지막으로 시작한 지역 변수를, 이름이 무효였으면 아무것도 되살리지 않음; `long`/`double` 지역 변수는 윗칸 레지스터에 다른 지역 변수가 시작(또는 restart)되면 끝남, wide 지역 변수가 시작(또는 restart)되면 윗칸의 것이 끝남; 값을 쓰는 명령어 바로 다음 주소에서 시작하는 지역 변수를 먼저, 그다음 쓰는 자리·읽는 자리의 지역 변수), 그 변수는 읽는 자리에 넣지 않음(작성자가 둔 변수 유지). 나머지 `rN`은 쓰는 명령어로(호출 결과는 먼저 `getInstance`·`toString`→클래스, `iterator`→`it`, `forName`→`cls`, `size` 등은 그대로, 그다음 `get`/`set`/`to`/`parse`/`read`/`format` 뒤 이름, 그 밖은 타입 이름+메서드 이름 `iIdx`; `new`는 클래스 이름, 이름 없는 클래스(`AnonymousClassN`)는 상위 클래스(`Object`면 첫 인터페이스) 이름; `array-length`→`length`), 아니면 타입으로(`int` `i`, `long` `j`, `boolean` `z`, 배열 `…Arr`, `String` `str` 등 별칭, 클래스 첫 글자 소문자, 세 글자 미만 소문자 이름은 `Var`). 이름 없는 매개변수(`vN`/`pN`)도 타입으로. Java 이름 규칙(ASCII 글자·숫자·`_`·`$`)에 안 맞는 이름(코틀린 망글 `send-JP2dKIU` 등)은 버림. 처음 나온 순서로 메서드(머리줄+본문)에서 쓰이는 다른 이름(멤버·호출 이름 제외)·예약어와 겹치면 끝 숫자+1 또는 2부터. 문자열·문자 리터럴과 주석 안은 바꾸지 않음; 이름 문자는 Java에 가깝게: 글자·`_`·`$`·통화 기호·연결 부호로 시작, 이어서 숫자(위첨자·분수·둘러싼 숫자 등 흔한 기타 숫자 제외)와 결합 부호(U+0300–036F만). rapym javac 85.32% 그대로(27,076개, 넣기 대비 새로 실패 0), 코퍼스 65→74/595. simple 출력은 그대로 | testapp `-m restructure smali`(이름 바뀐 기대값, `enum2`·`iArr`·`methodHandle`), `-m restructure names`(`Control.arithmetic`: 코드의 이름 `i`·`l`·`f`·`x` 유지, `d2`; `loops`: 매개변수 `values` 유지, 쓰기 다음에 시작하는 `sum`), `-m restructure names anonymous`(`runnable`, `intUnaryOperator`), 단위 테스트 `variable_names`·`debug_local_ranges`. 변이 잡힘: ASCII 검사·예약어·호출 이름 예약·멤버 순서·코드 이름 재지정·코드 이름 넣기·이름 없는 클래스·`Object` 건너뛰기·자리표시 이름·매개변수 이름 검사·머리줄·이름 바꾸기 전체·특수 호출 이름 순서·끝 주소 제외·빈 범위·restart 대상·restart/start 때 닫기·wide 아래/위 닫기·다음 주소 지역 변수·ASCII 밖 이름 문자·restart wide·기타 숫자·통화 기호. 남는 한계: 코드의 지역 변수 타입이 변수 타입의 상위 타입이면(`Runnable r`에 익명 클래스 값) 그 이름을 쓰지 않음; 메서드 밖으로 옮긴 helper 본문은 `rN` 이름 그대로(따로 된 범위라 컴파일에는 문제없음) |
| M6 괄호·비교(`-m restructure`: `simple::bare_between`, `simple::compared_test`) | 시작 | 규칙(참조 디컴파일러 `PrepareForCodeGen.removeParenthesis`, `ConditionGen.isArgWrapNeeded`·`addFloatCmpCompare`): 넣은 식은 같은 연산자(`+` `*` `&` `|`)의 왼쪽 피연산자이면 괄호 없이(`a + b + c`), 오른쪽은 `&` `|`만(`+`는 문자열 연결이거나 넓어질 수 있고 `*`도 넓어지면 값이 바뀜; 참조 디컴파일러는 둘 다 뺌), 비교(`==` `!=` `<` `>` `<=` `>=` `instanceof`)의 피연산자인 산술(`+` `-` `*` `/` `%`)도 괄호 없이. 넣는 자리의 이웃 연산자(공백으로 둘러싼 이항 연산자) 중 더 조이는 쪽(같으면 왼쪽: 연산자는 왼쪽부터 묶임)이 그 식을 갖는 연산자. 연산자가 섞인 식, 삼항, 대입·람다는 괄호. 두 불리언의 `&` `|` `^`는 불리언 식(넣을 수 있음). 비교 결과(`cmpl`/`cmpg`/`cmp-long`)를 0과 견주는 시험은(벗기는 괄호와 호출이 짝이고 두 값이 각각 온전한 값일 때만: `f(x > y)`의 `f(x`·`y)`는 아님; 괄호는 종류별로 짝) 비교한 두 값으로: `a op b`, NaN에서 시험이 참이면(`cmpl`의 `<` `<=`, `cmpg`의 `>` `>=`) `!(a op' b)`. rapym javac 85.32% 그대로(새로 실패 0), 코퍼스 74→75/595 | testapp `Inl.sum3`(`i + i2 + i3`), `ors`(`z | z2 | z3`), `fl`·`dg`·`lg`(`!(f >= 1.0f)`, `d < 0.0d`, `j > j2`), `shadow`(오른쪽 `+`는 괄호 유지). 단위 테스트 `compared_tests`. 변이 잡힘: 오른쪽 `+`·한 연산자·연산자 목록·비교·비교 세기·같은 세기의 부모·괄호 규칙 전체·불리언 식 타입·NaN·비교 바꾸기 전체·`Long.compare` 인자 괄호·두 값 일치·두 값 각각 짝·괄호 종류(살아남은 순서 검사와 삼항 검사는 다른 조건에 늘 포함되어 지움) | 남는 한계: 없음(불리언 접기는 다음 행) |
| M6 불리언 접기(`-m restructure`: `simple::fold_booleans`) | 시작 | 규칙(참조 디컴파일러 `TernaryMod`·`SimplifyVisitor`): 시험으로 고른 불리언 `L: { .. if (c) { z = false; break L; } z = true; }`은(그 레이블로 가는 곳이 이 `break` 하나일 때) `.. z = !c;`(`true`/`false`면 `z = c;`). 부정은 `!(x)`→`x`, `!x`→`x`, `==`↔`!=`, 이름·호출은 `!c`, 나머지는 `!(c)`(순서 비교는 NaN 때문에 뒤집지 않음). 블록 바로 아래 줄에 선언(`T x;`, `T x = ..;`)이 있으면 접지 않음(블록을 벗기면 이름이 밖으로 샘). `z = e;` 바로 다음 줄이 같은 들여쓰기의 `return z;`이고 `z`가 다른 데서 쓰이지 않는 불리언이며 앞에서 선언되었을 때 `return e;`. `return X ^ true;`·`name = X ^ true;` 한 줄 전체에서 `^`가 왼쪽 전체를 가질 때 `!X`. 접은 자리부터 이어 훑음(레이블을 접으면 그것을 감싼 블록부터: 이제 접힐 꼴로 끝날 수 있음). 메서드 글을 이름 붙이기 전에 접음. rapym javac 85.32% 그대로(새로 실패 0), 코퍼스 75→76/595(TestConditions6; TestCmpOp는 9개 중 8개, `long`은 `!(5L >= h)`) | testapp `Inl.gtb`·`eqb`·`notb`(`return f > 3.0f;`, `return i == i2;`, `return !z;`). 단위 테스트 `folded_booleans`·`declarations`. 변이 잡힘: 선언 판별(원시·`final`·초기값·타입 글자)·감싼 블록 다시 보기·모드 게이트·부정 네 갈래·`==` 위치·`^` 세기와 괄호·레이블 한 번·`break`·같은 변수·두 불리언·앞 줄 들여쓰기·돌려줄 때의 쓰임 수·타입·선언 순서·같은 들여쓰기 | 남는 한계: `long`/`int` 순서 비교의 부정은 타입을 몰라 `!(…)`로 둠, 불리언이 아닌 값의 삼항(`c ? a : b`)·`&&`/`||` 합치기는 아직 아님 |
| M6 조건 합치기(`-m restructure`: `simple::bool_test`, `fold_booleans`) | 시작 | 규칙(참조 디컴파일러 `IfRegionMaker.mergeNestedIfNodes`, `SimplifyVisitor`): 불리언을 상수와 견주는 시험(`x != false`, `x == true`, `x == false`, `x != true`; `x`가 왼쪽 피연산자 전체일 때)은 그 불리언(`x`, `x`의 부정; 전체를 감싼 바깥 괄호는 모두 벗기고: `(p == q) == false`는 `p != q`): `if`·`else if`·`while` 머리, 합치는 안쪽 시험, 시험으로 고른 불리언의 시험에서. `if (a) { if (b) { .. } }`(바깥은 안쪽 `if` 하나만, 어느 쪽도 `else` 없음, 줄 들여쓰기가 맞을 때)는 `if (a && b) { .. }`(`||`·삼항·대입이 든 쪽은 괄호; `while`은 합치지 않음). 바깥부터 아래로 접어 감싼 쪽을 다시 볼 필요 없음. rapym javac 85.32% 그대로(새로 실패 0), 코퍼스 76→78/595(TestConditions7·21) | testapp `Inl.nest`(`if (i >= 0 && i < iArr.length) {`), `flag`(`if (z) {`). 단위 테스트 `folded_tests`. 변이 잡힘: 빈 줄 건너뛰기·합치는 안쪽 시험과 고른 불리언의 시험 정리·상수 넷·왼쪽 피연산자 세기·괄호 벗기기·`while` 머리·`&&` 괄호·`if`만 합침·들여쓰기·안쪽 줄·바깥 닫기(합친 뒤 감싼 줄로 돌아가기는 바깥부터 접으니 같은 결과라 지움) | 남는 한계: else 쪽이 같은 꼴(`||`)과 `&` 불리언의 `&&` 바꾸기(부작용 없을 때)는 아직 아님 |
| M6 짧은 이름·import(`-m restructure`: `imports::shorten`, `ClassIndex`) | 시작 | 규칙(참조 디컴파일러 `ClassGen.useClassInternal`, `checkInnerCollision`, `checkInPackageCollision`): 클래스 파일 글을 다 쓴 뒤 그 파일이 부르는 클래스를 자바가 같은 클래스로 읽는 곳에서만 짧게. 파일 안 클래스는 최상위 클래스의 멤버부터(`In.Deep`), 최상위 클래스의 머리·어노테이션(멤버가 안 보임)과 최상위 클래스가 제네릭일 때(멤버 단순 이름이 타입 인자를 받음)는 그 클래스부터(`Top.In`). 다른 클래스는 그 최상위 클래스의 단순 이름부터(`Far.Sub`), 같은 단순 이름의 다른 클래스·변수와 타입 변수(파일의 필드·지역·인자, 조상에게 물려받은 필드)·파일 이름들이 시작하는 패키지·파일이 선언하거나 물려받은 멤버 클래스·같은 패키지의 다른 최상위 클래스가 없고 기본 패키지가 아닐 때. 같은 패키지와 `java.lang` 말고는 `import`(정렬, 패키지 줄 뒤). 메서드 이름과 선언 이름은 가리지 않음. 첫 이름이 지역 변수(필드 아닌 변수)인 점 이름은 그 변수의 멤버로 보고 그대로(필드면 긴 이름도 필드로 읽혀 짧게 써서 나빠질 것 없음). rapym javac 85.32→85.33%(새로 실패 0, 새로 통과 2), 코퍼스 78→92/595(리뷰 150 처리 뒤 javac 새로 실패 0) | testapp `Inl`(`import java.lang.invoke.MethodHandle;`·`import java.util.List;`, 짧게 쓴 줄들). 단위 테스트 `written_short`, `kept_long`, `own_classes`, `declared`. 변이 잡힘: 선언 낱말·낱말 경계·이름 뿌리·본문 시작·메서드 이름 건너뛰기·물려받은 필드·파일 필드·제네릭·머리·멤버 이름 하나·멤버와 최상위 가림·물려받은 멤버 클래스·변수·뿌리·파일 클래스 이름·단순 이름 하나·같은 패키지·패키지 충돌·java.lang·같은 패키지 import·정렬·빈 줄 뒤(기본 패키지 검사는 뿌리 검사와 같아 지움) | 남는 한계: 플랫폼 조상의 필드 이름은 모름(색인에 메서드만), 같은 단순 이름이면 둘 다 길게(jadx는 하나는 짧게) |
| M6 첫 대입에서 선언(`-m restructure`: `simple::declare_at_assign`) | 시작 | 규칙(참조 디컴파일러 `ProcessVariables.canDeclareAt`, `removeUnusedResults`): 맨 위에 맨몸으로 선언한 변수(`T x;`)는 처음 그 이름이 나오는 줄이 `x = e;` 문장(`e`에 `x` 없음)이고 그 뒤로 `x`가 그 줄의 블록 안에서만 나오며(들여쓰기가 덜한 줄이 블록 끝) 다시 선언되지 않을 때 그 줄에서 선언(`T x = e;`). 그 줄 말고 어디에도 안 나오고 `e`가 호출·`new`(맨 앞이 이름, `)`로 끝, 바깥 연산자 없음)면 값은 버림(`e;`). 주석과 멤버(`o.x`)는 이름이 나온 게 아님. 덜 들여쓴 줄이 `}`로 시작하지 않거나(점프를 남긴 메서드의 레이블) 사이에 레이블이 있으면 그대로(제어가 돌아올 수 있음). rapym javac 85.33%(새로 실패 0, 새로 통과 2), 코퍼스 92→99/595 | testapp `Control.arithmetic`(`int i = ((a << 3) >>> 1) ^ (~a);`, 두 갈래에서 대입하는 `d2`는 맨 위), `Inl`·`Lambdas` 줄들. 단위 테스트 `declared_at_assign`, `calls`. 변이 잡힘: 호출 판정 넷(맨 앞 이름·닫는 괄호·괄호 짝·바깥 연산자)·초기값 있는 선언·블록 끝·다시 선언·처음 나온 줄·오른쪽에 이름·대입 블록 밖·안 쓰인 값만 버림·호출만 버림·멤버는 이름 아님·대입만(짧은 이름: 지역 변수 뿌리·필드 뿌리·필드 이름 가림) | 남는 한계: 처음 대입이 여러 줄 식이면 그대로, 두 갈래 대입은 맨 위(가장 가까운 공통 블록 찾기는 참조 디컴파일러도 안 함), 주석에서만 레지스터로 가리키는 값(풀지 못한 명령)도 버림 |
| M6 한 번 쓰는 값 넣기(`-m restructure`: `simple::inline_single_use`) | 시작 | 규칙(참조 디컴파일러 `CodeShrinkVisitor.checkInline`: 한 번만 쓰고 디버그 이름 없는 변수): `T x = e;` 다음 문장(같은 깊이, 주석 건너뜀)이 `x`를 한 번 부르고 블록 안 다른 곳엔 없으며 디버그 주석(`// local ...: T x`)이 없을 때, 타입이 바뀌지 않는 자리에만 `e`를 넣음: `T`를 돌려주는 메서드의 `return x;`(람다 안은 아님), `T y = x;`, `new T[]{..}`의 원소 하나 전체(앞 원소가 리터럴이나 메서드의 매개변수·앞서 선언한 변수뿐: 필드·원소 읽기·나눗셈은 값보다 먼저 읽히거나 예외가 나므로 그대로, `, `·`{` 뒤와 `, `·`}` 앞). 변수 이름(디버그 이름)을 먼저 붙이고, 디버그 이름이 붙은 변수의 최종 이름(겹침을 피해 `t2`가 된 것, `restart local`로 다시 쓰인 것 포함)은 `renamed_keeping`이 돌려줘서 넣지 않음. 디버그 이름이 임시 이름(`r0`)과 같아도 디버그 변수로 치고, 형이 다른 local이 덮는 변수도(이름은 받지 않지만) 작성기 넣기·글 넣기 모두에서 남김. `}` 아닌 덜 들여쓴 줄(점프를 남긴 메서드의 레이블)이 블록 안에 있으면 그대로. 넣은 뒤 앞 문장을 다시 봄. rapym javac 85.33% 그대로(새로 실패 0), 코퍼스 99→104/595(TestArrayFill·2·3 등) | testapp `Inl.arr`(`return new int[]{1, i + 1, 2};`). 단위 테스트 `inlined_single_use`, `return_types`, `labels`. 변이 잡힘: 덜 들여쓴 줄(선언·넣기)·사이 레이블·레이블 이름·디버그 주석·한 번 쓰기·주석 건너뛰기·돌려주는 타입·같은 타입·배열 앞 호출·원소 경계 둘·배열 시작·람다·대입 줄·블록 낱말·앞 줄 다시 보기(레이블 `default` 검사와 넣기의 레이블 검사는 다른 검사와 같아 지움) | 남는 한계: 호출 인자·조건·필드 대입 자리는 아직 아님(오버로드·박싱으로 타입이 바뀔 수 있어 타입 정보 필요) |
| M6 레이블 없는 점프(`-m restructure`: `simple::unlabel_jumps`) | 시작 | 규칙(참조 디컴파일러: 루프 레이블은 필요할 때만): 줄 끝 `break X;`/`continue X;`(홀로, 레이블 뒤, 중괄호 없는 테스트 뒤)에서 `X`가 가장 안쪽 루프(`while`·`for`·`do`)의 레이블이고 `break`면 사이에 `switch`가 없을 때 `break;`/`continue;`로. 점프가 하나도 부르지 않게 된 루프 레이블은 지움(문자열 안 글은 부르는 것이 아님). 블록 레이블(`L0008: {`)은 그대로. 한 줄에 레이블이 여럿이면 모두 그 루프의 것. rapym javac 85.33% 그대로(새로 실패 0), 코퍼스 104→106/595(TestBreakInLoop2·TestSequentialLoops2·TestTryCatchInLoop 통과, TestNestedLoops5는 `continue;` 0개 단언이 `continue C0008;`로 우연히 맞던 것) | testapp `Inl.loop`(`if (i <= 0) continue;` 다음 `break;`). 단위 테스트 `unlabeled_jumps`. 변이 잡힘: switch 사이, 레이블 일치, 테스트 뒤·레이블 뒤 홀로, 블록 닫기, 남은 이름(공백 앞), 루프 꼴 `for`·`do`, 레이블 이름(문자열 속 `: `). 같은 결과라 지움: 이름 검사, `} ` 떼기 | 남는 한계: 같은 점프로 가는 이웃 테스트를 `||`로 합치기, 중괄호 없는 테스트의 `!= false` |
| M6 받는 쪽 생략(`-m restructure`: `simple::implicit_receivers`) | 시작 | 규칙(참조 디컴파일러 `InsnGen.needInvokeArg`·`makeInvoke`·`makeStaticFieldAccess`): `this.m(..)` → `m(..)`, 자기 클래스(쓰인 그대로의 이름)의 `C.m(..)` → `m(..)`(정적 메서드 안에서, 또는 상위 클래스가 `Object`이고 인터페이스를 구현하지 않으며(default 메서드) 클래스에 그 이름의 인스턴스 메서드가 없을 때만: 그 밖엔 Java가 같은 이름의 인스턴스 메서드를 고를 수 있음), 자기 클래스 정적 필드 `C.f` → `f`(클래스의 정적 필드 이름일 때만: 멤버 클래스 `C.D`·`C.class`·`C.this`는 그대로, 메서드 글에 `f`라는 다른 이름(변수·매개변수)이 있으면 그대로). 인스턴스 필드의 `this.`는 남김(참조 디컴파일러와 같음). 클래스 첫 단어가 한정자 아닌 자리(같은 이름 변수 `C C`)에 나오면 그 클래스 멤버는 그대로. 문자열·주석은 건드리지 않음. 익명 클래스 본문은 메서드 글에 들어오지 않으므로 가림 없음. rapym javac 85.33→85.34%(새로 실패 0, 새로 컴파일 2; 첫 시도의 `C.class`·멤버 클래스 형 이름 줄이기를 고침), 코퍼스 106→114/595 | testapp `Inl` 기대값(`arr[idx()] = iIdx;`, `RuntimeException runtimeException = e;`, `this.fld = i;` 유지). 단위 테스트 `implicit_receiver`. 변이 잡힘: 멤버 자리, 단어 사이 점, 단어 일치, 이름 앞 점, 한정자 검사·점, 호출, `this` 필드, 정적 필드 목록, 가리는 이름. 같은 결과라 지움: 키워드 검사, 필드 뒤 점 검사 | 남는 한계: 상속한 정적 멤버(`Super.m()`), 바깥 클래스 정적 멤버 |
| M6 catch 변수 이름(`-m restructure`: `simple::name_catches`) | 시작 | 규칙(참조 디컴파일러 `ModVisitor.processMoveException`·`BlockExceptionHandler`): 핸들러가 부르지 않으면 `unused`, 부르면 `java.lang.Throwable`은 `th`, 그 밖은 `e`; 메서드 안에서 겹치지 않게(`e2`, `unused2`; 다른 이름·매개변수와도). 디버그 이름 변수는 그대로. 헤더에서는 변수 자리만(형의 같은 단어는 그대로), 멤버(`this.e`)·문자열·주석은 부르는 것 아님. rapym javac 85.34% 그대로(새로 실패 0), 코퍼스 114→115/595 | testapp `Catchy`(`e`, `e2`), `Fin`(`th`), `Recv`·`RecvSub`(받는 쪽 제한). 단위 테스트 `caught_names`. 변이 잡힘: 이름 검사, 디버그 이름, 멤버·바뀔 이름 빼기, 빈 줄, 쓰임의 멤버, `Throwable`, 헤더 자리, 멤버 건너뛰기; 정적 문맥·`Object` 상위·인스턴스 이름·정적 거르기. 같은 결과라 지움: 짧은 `Throwable` 이름, 같은 이름 건너뛰기 | 남는 한계: catch 변수를 밖 변수에 옮기는 꼴(`ex = e;`)의 이름 |
| M6 오버로드 `null` 인자(`-m restructure`: 생성기 호출 인자, `Hierarchy::overloads`) | 시작 | 규칙(참조 디컴파일러 `MethodInvokeVisitor.searchCastTypes`: 형을 모르는 인자는 부르는 메서드의 형으로): 호출되는 클래스와 그 상위 형들(생성자는 그 클래스만)에 같은 이름·같은 인자 수의 메서드가 둘 이상이면 `null` 인자를 `(T) null`로(T는 명령어가 부르는 메서드의 매개변수 형). 그 밖의 인자는 그대로. 캐스트하지 않음: 받는 클래스·상위 형에 그 이름으로 클래스 형 변수(또는 그 배열)를 받는 메서드가 있을 때(`fallback::var_params`, 모든 dex, 메서드 키·매개변수 비트 단위(이름 단위면 같은 이름의 다른 오버로드 때문에 필요한 캐스트까지 빠짐); 지운 형으로 캐스트하면 매개변수화된 받는 쪽에 안 맞음; 메서드 자신의 형 변수는 캐스트하되 첫 bound가 (다른 메서드 형 변수를 거쳐) 클래스 형 변수거나 다른 매개변수 형이 그 형 변수를 아래 경계로만이 아니게 쓰면(그 매개변수가 쓰는 형 변수의 bound를 거쳐서도: `<T, U extends List<T>> m(T, U)`; 추론됨: `<T> q(T, List<T>)`, 자기 bound가 자기를 쓰면 `EnumSet.of(E, E...)`) 캐스트 안 함; `T`·`T[]`·`? extends T`로만 쓰이면(`<T, U extends T>`, `<T> m(T, T)`) 지운 형이 맞으니 캐스트, `clsp::inferred` 하나로 앱·플랫폼 같은 판단; bound가 둘 이상이고 모두 클래스인 메서드 형 변수 자리(배열 아님)는 지운 형이 다른 bound를 못 맞추니 교차 캐스트 `(Number & Runnable) null`, `clsp::ParamVars::bounds`; 첫 bound가 형 변수면 사슬 끝 변수의 bound로; 받는 쪽에서 가장 가까운 선언의 것만 봄(지운 형으로 재정의하면 지운 형; Java가 보는 대로: 받는 쪽의 멤버(상위의 private·인터페이스 static 아님, package-private은 받는 쪽부터 그 클래스까지 상위 클래스 사슬이 모두 그 패키지일 때만)이고 부르는 쪽이 접근할 수 있는 것(private은 같은 최상위 클래스, package-private은 같은 패키지, protected는 같은 패키지나 하위 클래스), `Hierarchy::declares`)), 받는 클래스·상위 형 가운데 플랫폼 클래스가 부르는 메서드를 그 자리에 클래스 형 변수(또는 그 배열, 또는 첫 bound가 거쳐서라도 클래스 형 변수인 메서드 형 변수; 앱의 `var_params`와 같은 기준, `clsp::class_vars`)를 받게 선언할 때(`ClspClass::var_params`: `core.jcst`의 제네릭 인자 형에서; `EnumMap.put(K,V)`, `Comparable.compareTo(T)`; 형 변수 없는 자리·클래스는 캐스트: `File.listFiles((FileFilter) null)`, `Thread` 상속 클래스의 `equals((Object) null)`, 메서드 자신의 형 변수 `arrayList.toArray((Object[]) null)`), 부르는 클래스가 이름으로 쓸 수 없는 형일 때(`nameable_from`: `Hierarchy::access`의 공개·비공개·패키지, 감싸는 클래스까지). 생성자 앞 문장 옮기기(`inert_before`, `argument_prologues`)는 캐스트한 `null`을 아무것도 계산하지 않는 값으로 봄. 오버로드 수는 원래 dex 이름으로 셈(이름이 바뀐 메서드도). 이름 바꾸기(모든 모드, `members`)는 고쳐 만든 이름이 클래스의 다른 dex 이름 메서드가 쓰는 이름이면(인자 수 무관) `_n`을 붙여 피함: 겹치면 호출이 둘을 오버로드로 보고 고름(매핑이 준 이름은 원래 오버로드일 수 있어 그대로, `--deobf`가 만든 이름은 고친 이름처럼 피함; 그대로 둔 이름·매핑 이름·상위 형에서 받은 이름은 메서드 순서와 무관하게 미리 셈, 한 이름을 여러 dex 이름이 쓰면 모두 기록; 받은 이름의 메서드를 먼저 정하고, 매핑 이름에 붙는 `_n` 후보도 겹침을 피함; 상위 형에만 있는 이름은 보지 않음). `T x = (T) null;`로 선언되고 블록 안 뒤에서 이름이 나오지 않는 변수는 지움(`dead_null`: 컴파일러가 복사본에 남긴 캐스트, null 캐스트는 실패하지 않음; 라벨·디버그 이름·`// local` 주석이 있으면 둠) — `this((String) null, 1)` 앞에 남던 죽은 문장. rapym javac 85.34→85.55%(새로 실패 0; 플랫폼 형 변수를 `core.jcst`로 정확히 본 뒤 +21, 모호 오류 45→15), 코퍼스 115→116/595 | testapp `NullBox`(자바: 클래스 형 변수 `put(null)`, `b.put(null)`, 배열 `many(null)`, 메서드 형 변수 `pick((Object) null)`, 같은 클래스의 비공개 클래스), `NullAccUse`(다른 클래스의 비공개 클래스·그 안의 공개 클래스·다른 패키지의 패키지 클래스는 그대로, 공개 멤버 클래스는 캐스트), `NullArg` `q((Object) null)`·`arrayList.remove(null)`·`sb.append((String) null)`·`enumMap.put(null, "x")`, `NullOwn`(플랫폼 상위 `Thread`: 앱 정적 `start((CharSequence) null)`, 플랫폼 `equals(null)`, 브리지 있는 `pass((CharSequence) null)`). 변이 잡힘: 형 변수 세 곳, 플랫폼 `Object`·이름, 접근 다섯 곳; testapp `NullArg`(`m((Integer) null)`, `only(null)`, `new NullArg((String) null)`, `pair(str, (Integer) null)`). 단위 테스트 `overload_counts`, `inert_starts`, `argument_statements`. 변이 잡힘: 개수 검사, 이름·인자 수, 인자 수 세기, `null`만, 생성자 앞 두 곳, 캐스트 문자 | 남는 한계: 형 인자를 정한 하위 클래스·구현을 받는 쪽으로 클래스 형 변수 자리에 넘기는 `null`(`sub.f(null)`: 받는 쪽 형 인자 치환이 있어야 함, bare면 모호 오류), 반환형에만 나오는 메서드 형 변수(`<T> List<T> wrap(T)`에 `(Object) null`이면 결과가 `List<Object>`: 지금은 결과를 raw 임시 변수로 받아 통과, 임시 변수를 식에 접으면 다시 볼 것), bound 중 호출하는 쪽이 이름 지을 수 없는 것이 있는 교차 캐스트 자리(bare로 둠), 추론되는 형 변수 자리의 `null`(`EnumSet.of(Color.RED, null)`: bare도 `(Enum)`도 실패, `(Color) null`이 필요해 추론이 있어야 함), 앱 클래스가 플랫폼 제네릭 클래스를 상속할 때 상위의 형 인자를 보지 않음(raw `HashMap` 상속 클래스의 `put(null, null)`이 앱의 `put(String,String)`으로 감, testapp `NullMap`), 원시 형 받는 쪽(`G g; g.m(null)`, `m(T)`와 `m(String)`)의 형 변수 자리 `null`은 bare로 둠(Java는 원시 형의 멤버를 지운 형으로 보므로 `(Object) null`이 맞지만, 받는 쪽 식이 원시 형인지(필드·매개변수·`this`는 제네릭 시그니처를 가짐)와 플랫폼 클래스가 제네릭인지(jcst에 클래스 형 매개변수 없음, `ParamVars`는 클래스·메서드 형 변수를 가르지 않음)를 엔진이 추적하지 않음; 잘못 짐작하면 매개변수화된 받는 쪽에서 컴파일이 깨짐. 리뷰 183 I1), 후보는 받는 쪽 형의 멤버 중 호출하는 쪽이 접근할 수 있는 것만(`Hierarchy::declares`; 리뷰 177 이후, 접근할 수 없는 Kotlin `DefaultConstructorMarker` 생성자 때문에 붙던 캐스트 23개 사라짐) |
| M6 오버로드 `null` 아닌 인자(`-m restructure`: `overload_casts`, `Hierarchy::overload_keys`·`assignable`, `Typed::raw_type_at`) | 시작 | 규칙(참조 디컴파일러 `MethodInvokeVisitor.isOverloadResolved`: 인자 형으로 맞는 오버로드가 부른 메서드 하나가 아니면 캐스트): 인자들의 정적 형(raw, 변수의 형; `(T) null`은 T, 모르면 매개변수 형)으로 같은 이름·인자 수의 다른 메서드가 맞고(참조는 대입 가능, 기본형은 같거나 넓히기; 상자·가변 인자 없이 = Java 1단계) 부른 메서드가 그보다 구체적이지 않으면(매개변수마다 대입 가능하지 않으면), 앞에서부터 매개변수와 형이 다른 참조 인자를 `null`과 같은 형(`null_cast`: 지운 형·교차 형, 추론되는 형 변수 자리면 캐스트 없음)으로 캐스트하고 더 맞는 다른 메서드가 없으면 멈춤. 부른 메서드가 인자 형에 안 맞아도(인터페이스는 검증기가 보지 않음) 같음. 후보(`other_overloads`, `null` 캐스트와 같이 씀): 가상·인터페이스 호출의 받는 쪽 변수 형이 명령어가 가리키는 클래스의 하위 형이면 그 형에서 찾음(그 형에만 있는 오버로드를 Java가 고르므로; 참조 디컴파일러 `getCallClassFromInvoke`), 받는 쪽 형의 멤버이고 호출하는 쪽이 접근할 수 있는 것만(상위 클래스 private, 인터페이스 static 제외). 측정: rapym javac 85.55%→85.56%, 새로 실패 0, 모호 오류 15→13. testapp `ArgOver`, `IfaceArg`. 남은 한계: 상자·가변 인자 단계(2·3단계)는 보지 않음, 남은 모호 13개 |
| M6 삼항(`-m restructure`: `simple::fold_booleans`의 `chosen`, `inline_single_use`의 `argument_at`·`known_type`·`cast_value`) | 시작 | 규칙(참조 디컴파일러 `TernaryMod`, `TernaryInsn` 코드 생성): 레이블 블록 `if (c) { z = a; break L; } z = b;`에서 두 값이 true/false가 아니면 `z = !c ? b : a;`(컴파일러가 둘째 값으로 뛰려고 조건을 뒤집으므로 뒤집어 씀). 자바가 삼항에 `z`의 형과 다른 형을 줄 때는 그대로: 값이 삼항·대입·람다·boolean 상수면 그대로, `byte`·`short`·`char` 변수의 `int` 상수는 캐스트(`(byte) 1`), `double` 변수는 한 값이 `double`일 때만(`int`/`long`과 `float`이면 `float`로 반올림), `Object`·`Number`·`Serializable`·`Comparable` 같은 넓은 형은 한 값이 숫자 상자가 아닌 것(`null`, `this`, 문자열, `new`·캐스트한 다른 클래스)일 때만(상자 둘은 풀려 넓혀짐). 불리언 값의 좁은 형은 `(c ? (byte) 1 : (byte) 0)`. 한 번 쓰는 값은 호출 인자 하나 전체(또는 그 인자의 기본형 캐스트의 피연산자)에도 넣음: 글로 형을 아는 값(리터럴, 기본형 캐스트, 같은 형 두 값의 삼항)이 변수 형과 같고(같은 오버로드), 받는 쪽이 없거나 `this`·지역 변수이며 앞 인자가 리터럴·지역 변수뿐일 때; 캐스트하는 상수 삼항은 상수마다 캐스트(`c ? 1L : 0L`, `c ? (char) 1 : (char) 0`). rapym javac 91.51% 그대로(새로 실패 0, 새로 통과 0; 오류 수 +143은 이미 실패하던 파일에서 javac가 더 깊이 검사한 것), 코퍼스 131→138/595 | 단위 테스트 `chosen_values`, `values_into_arguments`, `inlined_single_use`. | 남는 한계: 필드 대입(`this.f = ...`)·리터럴 아닌 인자 뒤 자리에는 아직 안 넣음, 형을 모르는 값의 인자 넣기 |
| M6 복합 대입(`-m restructure`: `simple::compound_assigns`) | 시작 | 규칙(참조 디컴파일러 `PrepareForCodeGen.modifyArith`, `SimplifyVisitor.convertFieldArith`, `InsnGen.makeArithOneArg`): 문장 `x = x op e;`를 `x op= e;`로, `+ 1`·`- 1`(`1`, `1L`)은 `x++;`·`x--;`로. `x`는 변수나 필드(`this.f`, `o.f`, `C.f`: 점으로 이은 이름; 호출·원소는 아님), `op`는 산술·시프트·비트 연산자, `e`는 `op`의 오른쪽 피연산자 전체(바깥에서 `op`보다 세게 묶는 연산자뿐이거나 괄호 하나; 괄호는 벗김). 같은 세기 연산자가 있으면 왼쪽으로 묶이므로 그대로(`n + a - b`). 출력에 문자열을 잇는 `+`가 없으므로(이어 붙이기는 호출로 씀) `+ 1`은 수를 더함. rapym javac 91.51→91.51%(새로 실패 0, 새로 컴파일 1), 코퍼스 138→143/595(TestArith3·TestArrayAccessReorder·TestArgInline·TestMoveInline·TestVariables5) | testapp `OwnLock`(`this.n++;`), `Inl`(`i *= 2;`, `i2 += i3;`), `Control`(`sum += (long) values[i];`). 단위 테스트 `compound_assignments` | 남는 한계: 식 안의 `a++`·`--pos`, 원소(`a[i] += 1`), `for` 헤더 |
| M6 끝에 루프가 있는 블록(`-m restructure`: 작성기 `Render::last_loop`, `rewhile`) | 시작 | 규칙(참조 디컴파일러 `LoopRegionVisitor`: 루프를 떠나는 첫 테스트를 루프 조건으로): 레이블 블록의 글이 같은 들여쓰기의 `while (true)` 루프 하나로 끝나면(블록 노드의 마지막이 아니어도, 앞 if의 이어지는 코드 안이어도), 루프 안에서 그 블록을 떠나는 `break L;`은 루프를 떠나는 것과 같으므로 루프의 것으로 바꾸고(`break;`), 첫 문장 `if (t) break L;`은 루프 조건(`while (!t)`)으로. 이전에는 블록에 루프 하나만 있을 때만. 락을 잡는 블록(`monitor_enter(`)과 핸들러가 떠나는 블록(`} catch (`)은 루프 하나뿐일 때만(동기화 복원이 그 `break`를 다시 읽음). rapym javac 91.51% 그대로(새로 실패 0, 오류 25773→25769), 코퍼스 143→146/595(TestBreakInLoop6·TestNestedLoops4·TestVariablesDefinitions2) | 코퍼스로 확인(작성기 단위 테스트는 cfg가 필요). 단위 테스트 `unlabeled_jumps`(레이블 둘인 `do`, 레이블 붙은 switch 너머) | 남는 한계: `if (!c) { i++; continue; } break;`의 뒤집기, `for` 헤더, 락·핸들러 블록 |
| M6 `for` 헤더(`-m restructure`: `simple::for_loops`) | 시작 | 규칙(참조 디컴파일러 `LoopRegionVisitor.checkForIndexedLoop`): 바로 앞(주석만 사이에)에 `T i = e;` 선언이 있는 `while (c) { ..; u; }`를 `for (T i = e; c; u) { .. }`로. `c`가 `i`를 읽고, 본문 마지막 문장 `u`가 `i`를 한 걸음 옮기며(`i++`, `i--`, `i += v`, `i -= v`; `v`는 수이거나 본문이 선언하지 않는 이름), 본문의 다른 곳은 `i`를 바꾸지 않고, 루프 뒤에서 `i`를 부르지 않으며, 이 루프로 이어지는 `continue`가 없을 때만(`for`에서는 `u`를 먼저 돌림). 레이블은 그대로. rapym javac 91.51% 그대로(새로 실패 0, 오류 25769 그대로), 코퍼스 146→149/595(TestConditionInLoop·TestLoopDetection2·TestNestedLoops2) | 단위 테스트 `for_loops_from_indexed_whiles`(레이블, 걸음 폭, 다른 루프의 `continue`, 남겨 두는 13가지, 루프 둘) | 남는 한계: 앞에서 선언만 한 변수(`int i;`), 루프 뒤에서 다시 선언하는 같은 이름, 컬렉션 for-each(참조의 `checkIterableForEach`) |
| M6 배열 for-each(`-m restructure`: `simple::array_for_each`) | 시작 | 규칙(참조 디컴파일러 `LoopRegionVisitor.checkArrayForEach`): `for (int i = 0; i < n; i++) { T x = a[i]; .. }`(`n`은 바로 앞 `int n = a.length;`이거나 `a.length` 자체)를 `for (T x : a) { .. }`로. 원소 읽기가 본문 첫 문장이고, 본문의 다른 곳이 `i`를 부르지 않으며, `a`(변수)와 `n`을 바꾸지 않을 때만. `n`의 선언은 본문과 블록의 나머지가 부르지 않으면 지우고, 모든 루프를 바꾼 뒤, 바로 앞(주석만 사이에)의 배열 선언 `T[] a = e;`를 `a`를 다른 곳에서 부르지 않고 `e`가 `null`이 아니면 지우고 `e`를 헤더에 씀(한 번만 읽힘은 같음; 두 단계라 배열의 배열도 바깥 루프까지 바뀜: `for (int[] row : a) { for (int v : row) }`). 바꾸는 줄에 주석이 있으면 그대로 둠. rapym javac 91.51% 그대로(새로 실패 0, 오류 25769 그대로), for-each 0→484, 코퍼스 155→156/595(TestArrayForEach2) | 단위 테스트 `array_for_each_from_indexed_loops`(레이블, `a.length` 경계, 배열 선언 넣기(리터럴 포함), 배열·길이를 남기는 경우, `null`, 배열의 배열, 남겨 두는 12가지) | 남는 한계: 원소를 본문 중간에서 읽는 루프, 필드 배열(`this.f[i]`), 받는 형으로 형 인자를 추론하는 제네릭 메서드 값(`String[] a = empty();`를 헤더에 넣으면 `T`가 `Object`가 됨; 텍스트로는 모름) |
| M6 컬렉션 for-each(`-m restructure`: `simple::iterable_for_each`) | 시작 | 규칙(참조 디컴파일러 `LoopRegionVisitor.checkIterableForEach`): `Iterator it = e.iterator(); while (it.hasNext()) { T x = it.next(); .. }`를 `for (Object x : e) { .. }`로(원소 형은 `Object`만: `e`가 raw 형일 수 있음). `e`는 호출의 수신자 전부여야 함(괄호 밖 연산자도 앞 연산자도 없는 후위식 하나(괄호 묶음으로 시작하면 그 뒤가 `.`·`[`일 때만: `((Map) m).keySet()`), 또는 괄호로 감싼 식: `(T) a.iterator()`·`c ? a.iterator() : b.iterator()`·`x = a.iterator()`는 그대로). 선언이 루프 바로 앞(주석과 리터럴 선언 `boolean z = false;`만 사이에; 그 선언들은 제자리이고, 그 이름을 `e`가 부르지 않을 때만)이고, 원소 읽기가 본문 첫 문장이며, `it`을 본문의 다른 곳과 블록의 나머지에서 부르지 않을 때만. `e`가 `Iterable`임은 텍스트로 모르니, 메서드의 `iterator` 호출이 모두 인스턴스 호출(`super` 아님)이고 인자 없이 `java.util.Iterator`를 주며 계층에서 `Iterable`로 알려진 클래스에 대한 것일 때만 돈다(`iterators_iterable`). `e`를 감싼 괄호 한 겹은 뺌. rapym javac 91.51% 그대로(새로 실패 0, 오류 25769 그대로), for-each 484→2433, `while (it.hasNext())` 2378→429, 코퍼스 156/595 그대로(TestIterableForEach들은 `for (String s : a)`를 원함) | 단위 테스트 `iterable_for_each_from_iterator_loops`(형 인자, 레이블, 괄호, 리터럴, 짧은 이름, 사이의 리터럴 선언, 남겨 두는 20가지) | 남는 한계: 루프 앞에 선언이 없는 반복자 |
| M6 형이 있는 for-each(`-m restructure`: `simple::typed_for_each`) | 시작 | 규칙: `for (Object x : a) { T y = (T) x; .. }`를 `for (T y : a) { .. }`로(참조 디컴파일러는 제네릭 형으로 원소 형을 정함). `a`가 선언 형이 표준 컬렉션(`java.lang.Iterable`, `java.util`의 `Collection`·`List`·`Set`·`Queue`·`Deque`와 구현들; 이름이 온전히 쓰인 것만) 하나의 형 인자 `T`(또는 `? extends T`)인 매개변수이고, 본문의 다른 곳이 `x`를 부르지 않을 때만(원소는 똑같이 `T`로 형 변환됨). rapym javac 91.51% 그대로(새로 실패 0), 코퍼스 156/595 그대로(TestIterableForEach는 헤더가 맞고 디버그 주석 때문에 실패) | 단위 테스트 `typed_for_each_over_generic_parameters`(`Iterable`·`List`·`? extends`, 남겨 두는 10가지) | 남는 한계: 지역 변수·필드의 제네릭 형(이 단계 텍스트에는 매개변수의 것만 있음; 지역 변수의 형 변수 원소 `for (T s : set)`도 그래서 남음) |
| M6 else-if 연결(`-m restructure`: `simple::else_chains`) | 시작 | 규칙: `else`가 없는 `if (c) { ..; break L; }` 뒤의 코드가 블록 `L: {`의 끝으로 이어질 때(그 사이 감싸는 블록이 모두 `if`·`else` 가지이고 그 끝마다 `}`만 있음; 루프·`try`·`switch`·case·람다 블록은 아님), `break`를 지우고 그 블록의 나머지 문장을 `else { .. }`로 감쌈(`break`가 가던 곳과 같음; 나머지가 없으면 `break`만 지움). 그런 `if`가 잇달아 있으면(사이에 주석만; 주석은 뒤 가지의 첫머리로) 한 번에 `if .. else if .. else`로 씀(긴 연결도 한 차례에, 들여쓰기가 `if`마다 깊어지지 않음; 훑은 줄은 작업 예산에서 뺌). 그다음 `if` 연결 하나만 든 `else { if .. }`를 `else if ..`로(참조 디컴파일러 `IfRegionVisitor.markElseIfChains`; `if` 앞의 줄 주석은 그 가지의 첫머리로 옮김). 아무도 부르지 않게 된 레이블 블록은 `switch_breaks`가 풂. 같은 커밋: 블록·루프 쓰기가 클래스의 자리(메서드의 것이 아님)를 넘겨 실패하면 `goto`로 조용히 쓰지 않고 본문이 너무 크다고 알려 클래스를 큰 한도로 다시 씀(전에는 첫 시도 한도 안에 들면 `goto` 판이 남음: PostHog.setup). 더 큰 한도가 남지 않은 마지막 시도에서는 예전처럼 `goto`로 씀(`Ctx::larger_limit`). 실패한 시도의 예산이 바닥나면 같은 한도에서 한 번 더 `goto`로 씀(클래스를 빠뜨리지 않음). `if`가 들여쓰기 160칸(40단)보다 깊으면 고치지 않음(`DEEPEST_ELSE`: `if`와 문장이 번갈아 나올 때 끝없이 깊어지지 않게), 쓴 글은 작업 예산에서 뺌, `L`의 끝에 닿지 않는 연결은 한 번만 훑음. 중괄호 없는 `if (c) break L;` 뒤에 `L`의 끝까지 코드가 있으면 `if (!c) { .. }`로 씀(코퍼스 TestElseIfCodeStyle). rapym javac 91.51% 그대로(새로 실패 0; 오류 25769→25828은 이미 실패하던 생성자에서 `final` 필드 대입이 가지마다 하나씩 보고된 것), 레이블 블록 58566→38166, `else if` 0→2949, `goto` 5491→5462, 코퍼스 156→157/595(TestElseIf) | 단위 테스트 `else_chains_from_breaks_out_of_a_block`(연결, 레이블 풀기, 중첩 가지, 뒤에 아무것도 없는 연결, `if` 600개 연결, `try` 안, 남겨 두는 5가지, 주석 든 `else { if }`, 다른 것이 든 `else`) | 남는 한계: 가지에 `break`만 있는 `if`(부정해서 감싸기), 이미 `else`가 있는 `if`, `return`·`throw`로 끝나는 가지 뒤의 불필요한 `else` 지우기(참조의 `removeRedundantElseBlock`) |
| M6 점프 조건 합치기(`-m restructure`: `simple::fold_booleans`) | 시작 | 규칙: 레이블 붙은 `L: while (x != false)`와 중괄호 없는 `if (c) jump;`(`break`·`continue`·`return`·`throw`)의 `x != false`·`x == true` 꼴 검사를 불리언으로. 잇단 `if (a) J; if (b) J;`(같은 점프)를 `if (a \|\| b) J;`로, `if (a) { if (b) J; }`(다른 것 없음, `else` 없음)를 `if (a && b) J;`로(참조 디컴파일러 `IfMakerHelper.mergeNestedIfNodes`; `\|\|`의 피연산자인 `&&`는 괄호로, 참조처럼). 그다음 `L: { M: { if (c) break M; z = a; break L; } z = b; }`를 `z = c ? b : a;`(불리언이면 `c`나 그 부정)로, 이어 `return z;`로. rapym javac 91.51% 그대로(새로 실패 0; 오류 25831→25841은 이미 실패하던 생성자의 `final` 대입 보고), 레이블 블록 37724→31888, `== false`·`!= false` 검사 14523→3033, `else if` 2949→4905, `&&`·`\|\|` 든 `if` 9480→11980, 코퍼스 157→159/595(TestConditions, TestNestedLoops)  차례마다 메서드 글 전체를 훑는 몫을 작업 예산에서 뺌(다 쓰면 다른 패스처럼 그 메서드는 패스 전 글로 남음). | 단위 테스트 `jumps_joined_by_their_tests`(레이블 붙은 `while`, 예산, 첫 `) `까지의 검사, 괄호, `return` 점프, 남겨 두는 4가지, 값 선택), `else_chains_from_breaks_out_of_a_block`(번갈아 300쌍의 깊이 상한, 반복문 안 2000개 연결의 작업량, `if (!c) break L;` 뒤집기와 남겨 두는 3가지) | 남는 한계: `while (c) { if (d) break; .. }`를 `while (c && !d)`로(순서 비교의 부정은 형을 알아야 함: `b <= 2`→`b > 2`), `if (c) { break L; }` 중괄호 꼴 뒤집기 |
| M6 정수 리터럴(`-m restructure`: `int_literal`) | 시작 | 규칙: `-m restructure`에서 -9..9 밖의 `int` 상수에 붙이던 `/* 0x.. */` 주석을 쓰지 않음(참조 디컴파일러는 십진수만: `StringUtils.formatInteger`; 앱 리소스 id의 이름 주석은 그대로). 다른 모드는 그대로. 같은 커밋: `while (it.hasNext())`의 요소를 다음 문장에서 바깥에 선언된 변수에 바로 옮기고(`y = (T) x;`) 그 변수를 루프 뒤에서 읽으면 for-each로 바꾸지 않음(참조는 요소가 루프 밖에서 쓰이면 바꾸지 않음: `LoopRegionVisitor.usedOnlyInLoop`; 코퍼스 TestLoopDetection5). rapym 리터럴 주석 115017→0, `!= false`·`== false` 검사 3033→861(레이블 붙은 `while`), for-each 2514→3766, javac 91.51→91.52%(새로 고쳐짐 4, 새로 실패 0), 코퍼스 159→165/595(TestConditions16·4, TestLoopCondition3·4, TestIterableForEach4, TestLongCast, TestTypeResolver9; TestLoopRestore3은 실패로) | 단위 테스트 `iterable_for_each_from_iterator_loops`(바깥 변수로 옮기는 두 꼴), testapp 91건 | 남는 한계: TestLoopRestore3(smali)에서 참조는 바깥 레이블로 나가는 `break`가 든 반복자 루프를 `while`로 남김(우리는 for-each; 의미는 같음) |
| M6 루프 끝 뒤집기(`-m restructure`: `simple::loop_tails`) | 시작 | 규칙: 루프(`while`·`for`·`do`, 레이블 붙은 것도) 본문이 `if (c) { S continue; } break;`로 끝나면 `if (!c) break; S`로, `if (c) continue; break;`로 끝나면 `if (!c) break;`로(`continue`·`break`는 그 루프의 것: 레이블 없음이나 그 루프의 레이블). `c`가 참이면 `S` 뒤 다음 차례, 거짓이면 루프를 나감은 같음. 그러면 본문 끝의 `i++`로 `for_loops`가 `for`를 만듦(코퍼스 TestIndexedLoop). 고친 루프 안의 루프도 이어서 봄. 고칠 때마다 쓴 글과 뒤로 밀리는 줄(32줄에 1)을 작업 예산에서 뺌(`else_chains`도 같이). 순서 비교는 형을 모르면 뒤집지 않음(`!(i <= 0)`: NaN). rapym `if (..) continue;` 3032→2781, `for` 9625→9686, javac 91.52% 그대로(새로 실패 0), 코퍼스 165→167/595 | 단위 테스트 `loop_tails_ending_in_a_break`(중괄호 꼴, 한 줄 꼴, `for`, 레이블 붙은 `do`, 남겨 두는 7가지), testapp `-m restructure smali` 기대를 `if (!(i <= 0)) break;`로 | 남는 한계: 정수 순서 비교의 부정(`i > 0`)은 형 정보가 있어야 함 |
| M6 switch의 `break`(`-m restructure`: `simple::switch_breaks`) | 시작 | 규칙(참조 디컴파일러 `SwitchRegionMaker.insertBreaks`: case를 떠나는 출구마다 `break`): (1) `default`가 없는 switch가 레이블 블록 바로 안에 있고 그 뒤에 블록 끝까지 문장이 있으며, 어느 출구도 그 문장으로 이어지지 않으면(마지막 case가 `return`·`throw`·`continue`·바깥 블록으로의 `break`로 끝나고, switch를 떠나는 `break;`가 없음) 그 문장들을 `default`로 옮김. 끝이 정상 종료면 `break;`를 붙이고, 블록으로 끝나 확실히 정상 종료하지 않으면 붙이지 않으며, 모르면 옮기지 않음. (2) switch 안(루프·다른 switch 사이 없음)의 `break L;`은 L 블록이 그 switch 바로 뒤에서(레이블 블록의 끝만 사이에) 끝나면 `break;`로. (3) 아무 점프도 부르지 않게 된 레이블 블록은 블록 안 선언을 뒤에서 부르지 않을 때 풀어 씀. 코퍼스 149→154/595(TestSwitchFallThrough·TestSwitchInLoop8·TestSwitchInLoop9·TestSwitchNoDefault·TestSwitchSimple) | 단위 테스트 `switch_breaks_leave_the_switch`(겹친 블록, 루프 안 `break`, 남겨 두는 넷, 블록으로 끝나는 둘, 선언이 뒤에서 쓰이는 블록) (4) case 블록 `case K: {`이 `break;`로 끝나고 그 바로 안 마지막 `if (c) { ..; break; }`(else 없음)가 있으면 `if (c) { .. } else { .. } break;`로(참조의 `SwitchBreakVisitor.ExtractCommonBreak`; 코퍼스 154→155, TestSwitchBreak2). 단위 테스트 `one_break_after_an_if_leaving_a_case` | 남는 한계: case 블록 중괄호, else-if 사슬 |

각 단계에서 **jadx보다 나쁜 카테고리가 있으면 원인을 이 문서 2장 표에 추가**한 뒤 진행한다.

모든 완료 기준은 `bench/results/`의 측정 결과로만 판정한다(0.2). "jadx 대비"는 같은 입력·같은 환경에서 잰 기준선과의 비교를 뜻한다.

---

## 7. 보류 · 범위 밖

- GUI의 디버깅·브레이크포인트·플러그인, 동적 분석: 지금은 APK 정적 분석만 한다. 붙일 자리는 5장의 확장 지점에 둔다.
- smali 디버거, jadx 스크립트(.jadx.kts), jadx 플러그인 호환
- `jsr`/`ret`(구형 Java 바이트코드, #2039)
- Kotlin 코루틴 상태 머신 복원(#2219)

---

## 8. 참고

- 구조화 알고리즘
  - Norman Ramsey, *Beyond Relooper: Recursive Translation of Unstructured Control Flow to Structured Control Flow* (ICFP 2022)
  - Yakdan et al., *No More Gotos* (NDSS 2015, DREAM)
  - Brumley et al., *Native x86 Decompilation Using Semantics-Preserving Structural Analysis* (Phoenix, 2013)
  - Vineflower(Fernflower 포크)의 `DomHelper`, `FastExtendedPostdominanceHelper`
- 지배자: Cooper, Harvey, Kennedy, *A Simple, Fast Dominance Algorithm*
- SSA: Cytron et al. (1991). out-of-SSA는 Boissinot et al. (2009) 참고
- 코드 검색: Russ Cox, *Regular Expression Matching with a Trigram Index*
- jadx 참고 파일: `core/Jadx.java`(패스 순서), `core/ProcessClass.java`(수명 주기), `V/regions/maker/*`, `V/typeinference/*`, `V/blocks/*`, `codegen/ClassGen.java`, `jadx-core/src/test/java/jadx/tests/api/IntegrationTest.java`(테스트 파이프라인)
