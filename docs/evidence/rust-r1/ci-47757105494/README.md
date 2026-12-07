# R1: итоговые Windows/Linux evidence

Дата: 7 декабря 2026 года. [Rust CI run 47757105494](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494) завершился успешно на обеих платформах. Этот пакет подтверждает завершение R1: контракты и работающий вертикальный срез с четырьмя MCP tools и одним ресурсом. Полный интерфейс, индексирование с настоящим Trust, экспорт и переключение production остаются последующими этапами [плана миграции](../../../RUST-MIGRATION-PLAN.md).

## Исходники и происхождение результатов

| Идентификатор | Значение |
|---|---|
| Ветка | `migration/rust-r1` |
| Проверенный branch head | `1ae97b17a6e37966583d1f75dd52cebd385b2a0f` |
| Фактический checkout PR jobs | `2ae8e1ccd6dd5d81674c174d202a5c58458ae0fd` |
| Первый parent merge commit | `dafa82272a627c1856fcb6388037926d04a6bcaf` |
| Второй parent merge commit | `1ae97b17a6e37966583d1f75dd52cebd385b2a0f` |
| Bun baseline corpus | `85296773d02bd1dd9ac0df482e27b785be55faa1` |
| Trust gitlink | `6666e94ca8231ba45d951137b086dabe9f1ab66b` |
| Rust / Cargo | `rustc 1.100.1 (20ddd0171 2026-11-25)` / `cargo 1.100.1 (3acc79c0c 2026-11-05)` |
| Состояние checkout при сборке и измерении | Чистое на обеих платформах |

PR workflow собирал merge commit, а не только head ветки. Родители merge commit проверены через Git. Branch head также прошёл отдельный [push run 47757100887](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757100887); численные результаты ниже относятся именно к PR run `47757105494`.

| Платформа | Job | Artifact |
|---|---|---|
| Linux, `x86_64-unknown-linux-gnu` | [146422857657](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494/job/146422857657) | [16032975531](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494/artifacts/16032975531) |
| Windows, `x86_64-pc-windows-msvc` | [146422857969](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494/job/146422857969) | [16032238461](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494/artifacts/16032238461) |

Семь JSON-отчётов и `features.txt` каждой платформы скопированы из CI artifact побайтно. `rust-tests.txt` содержит извлечённые неизменённые строки job log, включая все `test result` blocks; `artifact-source.json` фиксирует источник загрузки, IDs и SHA-256 исходного ZIP. Бинарники, ZIP и дубликаты LICENSE в этот каталог не копировались. При подготовке пакета фактические бинарники прочитаны для проверки размера, SHA-256 и embedded UI, без их повторного выполнения.

## Результаты обязательных проверок

| Проверка | Linux | Windows |
|---|---:|---:|
| Cargo fmt / Clippy `-D warnings` / release build | Passed | Passed |
| Rust unit/integration tests | 83 passed | 86 passed |
| Failed / ignored / filtered Rust tests | 0 / 0 / 0 | 0 / 0 / 0 |
| Legacy protocol/CLI/HTTP replay | 131 passed | 131 passed |
| Framing/recovery cases | 62 passed | 62 passed |
| Process shutdown cases | 6 passed | 7 passed |
| Native package / isolated executable | Passed | Passed |
| Fresh-process startup/memory samples | 5 passed | 5 passed |

Числа Rust tests получены суммой всех `test result` blocks, включая нулевые main/doc-test blocks без увеличения счётчика. Windows выполняет ещё три unit tests управляемого stdio. Legacy replay проверяет явно ограниченную проекцию каталога: `references`, `call_hierarchy`, `get_version`, `reset_graph` и `st://files/list`. Он не принимает отсутствующие 17 tools или остальные resources за реализованные.

Shutdown suite проверяет сигнал до initialize, после реального DB query, при partial frame и при блокировке stdout; отдельно — EOF с оставленным непрочитанным stdout и закрытие stdout при открытом stdin. Windows добавляет чтение `CONIN$`. Во всех случаях child завершён без forced kill; после открытия БД проверены получение блокировки записи через `BEGIN IMMEDIATE`, rollback и rename, восстановлены прежние discovery files и освобождён HTTP listener. `closed-output` намеренно возвращает exit code 1 после cleanup; остальные случаи — 0. EOF с брошенным stdout завершился примерно за 8 секунд на обеих платформах в соответствии с bounded SDK drain/transport close. Это доказательство cleanup и наблюдаемой ошибки доставки, а не гарантии доставки непрочитанных ответов. `CONIN$` проверяет завершение чтения, не Unicode-совместимость MCP через консоль.

## Идентичность бинарников и native зависимости

| Платформа | Размер, bytes | SHA-256 |
|---|---:|---|
| Linux | 7 116 528 | `7f94524c3250910ae00bc4ae4c0ce3e677a3c58887d0cb07244721ea3c9f7390` |
| Windows | 7 679 488 | `4d7fc0474f97bb82ec589b7c9b5a0ba53f0ec22bac9483df0b9c37cbfa325e71` |

Фактические размеры и SHA-256 совпадают с build-profile, replay, framing, shutdown, native-package и startup-memory отчётами соответствующей платформы. `build-profile` содержит контекст checkout, а не встроенную аттестацию revision; связь обеспечивает последовательность CI build → gates → upload одного binary. Размеры и hashes относятся к этим сборкам, не ко всем сборкам того же исходного кода.

Linux imports: `ld-linux-x86-64.so.2`, `libc.so.6`, `libgcc_s.so.1`, `libm.so.6`. Package gate не обнаружил неожиданных или неразрешённых библиотек, RPATH/RUNPATH либо библиотек вне системных каталогов. Фактическая требуемая GLIBC — **2.34**.

Windows imports: `api-ms-win-core-synch-l1-2-0.dll`, `bcryptprimitives.dll`, `kernel32.dll`, `ntdll.dll`, `ws2_32.dll`. Все входят в принятый системный набор; отдельные SQLite/MSVC CRT DLL не импортируются. Для каждой платформы копия единственного executable успешно выполнила `--version` в пустом каталоге без Bun/Node в PATH и без соседних библиотек. Hosted runner не приравнивается к чистой установленной пользовательской ОС; системные DLL/библиотеки остаются необходимыми.

Различия platform profiles объяснены отдельно:

- SHA-256 `Cargo.lock`, `rust-toolchain.toml` и `.cargo/config.toml` на Windows точно соответствуют CRLF-вариантам тех же файлов Linux checkout; содержательные изменения конфигурации не обнаружены.
- Embedded CSS и JavaScript имеют одинаковые bytes/hash. `index.html` имеет 501 byte на Linux и 515 bytes на Windows; извлечённые из бинарников bytes различаются только 14 символами CR. Каждый external replay сравнил HTTP bytes с собственным UI build без нормализации.
- Resolved package inventory зависит от target: 182 записи Linux и 181 Windows. Это включает dependency mechanism probes и не означает, что все пакеты вошли в release binary. Фактические features сохранены отдельно; inventory не заменяет security/license audit.

## SQLite profile

Оба store test jobs сформировали свежий `sqlite-profile.json`. Runtime configuration одинакова: SQLite **3.54.1**, `journalMode=wal`, `foreignKeys=true`, `synchronous=1`, `cacheSize=-64000`, `busyTimeoutMs=5000`, `migrationWarnings=[]`.

Одинаковый SQLite source ID:

```text
2026-10-16 14:45:20 555e07ef33f69a0957d24d8e555b702464a131d6f1607f4c3c1e4551e8e6ca76
```

Compile options отличаются только следующими значениями; полный список сохранён в исходных отчётах.

| Свойство | Linux | Windows |
|---|---|---|
| Atomic intrinsics | `ATOMIC_INTRINSICS=1` | `ATOMIC_INTRINSICS=0` |
| Compiler | `COMPILER=gcc-15.2.0` | `COMPILER=msvc-1952` |
| Mutex backend | `MUTEX_PTHREADS` | `MUTEX_W32` |

## Startup и память

Каждый target измерялся пятью новыми процессами в отдельных временных workspace с восстановленной captured DB. Успешные initialize и настоящий seeded `references` query проверялись по ожидаемому ответу. Все пять samples на каждой платформе завершились с exit 0, без emergency reap и cleanup errors; artifact не изменился во время измерения.

| Метрика | Linux median | Windows median |
|---|---:|---:|
| Launch → initialize, ms | 2.922 | 19.864 |
| Launch → query ready, ms | 4.209 | 24.556 |
| First query round trip, ms | 1.232 | 4.619 |
| Shutdown, ms | 1.150 | 3.426 |
| Resident bytes after query | 8 597 504 | 7 770 112 |
| Resident MiB after query | 8.199 | 7.410 |

В таблице времена округлены до трёх десятичных знаков; исходные samples, min/median/max и точные численные значения находятся в `startup-memory.json`. Linux host: `7.0.0-1020-azure`, x86_64. Windows host: `2025Server`, AMD64. Linux RSS получен из `/proc/PID/status`; Windows resident memory — `GetProcessMemoryInfo.WorkingSetSize`.

OS caches не очищались. Это запуск нового процесса с Python/stdio/reader overhead, а не disk-cold benchmark. Пяти samples недостаточно для устойчивой оценки p95, и эти разные hosted runners не образуют сравнение производительности ОС. Срез из четырёх tools также не сравнивается здесь с полным Bun-продуктом, реальным Trust или полным индексированием.

## Исправление первого Windows verifier run

В [предыдущем PR run 47756426223](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47756426223) Linux прошёл проверки. Windows прошёл Rust tests, legacy replay и framing, а shutdown verifier получил `PermissionError` в пяти случаях, открывавших БД; `before-initialize` и `console-input` прошли. Проверяющий Python-код использовал `with sqlite3.connect(...) as db`, который завершает транзакцию, но оставляет connection открытым. Таким образом, сам verifier удерживал Windows file handle перед DB rename и удалением временного workspace.

[Commit 1ae97b1](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/1ae97b17a6e37966583d1f75dd52cebd385b2a0f) добавил `contextlib.closing` в [shutdown verifier](../../../../scripts/verify-rust-shutdown.py). Проверки `BEGIN IMMEDIATE`, rollback, rename и обратного rename сохранены; Rust runtime этим исправлением не менялся. Финальный run повторно прошёл все семь Windows shutdown cases. Старый неуспешный run не переименован в успешный, а прежние [Linux evidence](../linux/README.md) сохраняют исходные значения.

## Регрессия существующего Bun-продукта

Отдельный [production CI run 47757105506](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105506) успешно проверил тот же branch head и PR merge checkout. [Windows job 146422857568](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105506/job/146422857568) выполнил typecheck, lint, сборку pinned Trust и standalone продукта, **90 Bun tests / 526 assertions / 7 files**, затем пять групп smoke checks. [Dashboard job 146422857823](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105506/job/146422857823) прошёл **28 state tests / 90 assertions** и **17 browser tests**.

Это регрессионные проверки действующего TypeScript/Bun-продукта. Они не доказывают перенос полного dashboard, Trust integration или всех MCP tools в Rust. Сохранены [summary и artifact metadata](production-regression/summary.json), [Windows test/build/smoke excerpt](production-regression/windows-production-tests.txt) и [dashboard excerpt](production-regression/dashboard-tests.txt).

## Сохранённые исходные отчёты

| Файл | Linux | Windows |
|---|---|---|
| Build/toolchain/lockfile/UI/dependency profile | [build-profile.json](linux/build-profile.json) | [build-profile.json](windows/build-profile.json) |
| Resolved feature tree | [features.txt](linux/features.txt) | [features.txt](windows/features.txt) |
| Все Rust test-result blocks и test log excerpt | [rust-tests.txt](linux/rust-tests.txt) | [rust-tests.txt](windows/rust-tests.txt) |
| Captured legacy replay | [contract-replay.json](linux/contract-replay.json) | [contract-replay.json](windows/contract-replay.json) |
| Malformed/oversize frame recovery | [framing-contract.json](linux/framing-contract.json) | [framing-contract.json](windows/framing-contract.json) |
| Process shutdown | [shutdown-contract.json](linux/shutdown-contract.json) | [shutdown-contract.json](windows/shutdown-contract.json) |
| SQLite version/configuration/compile options | [sqlite-profile.json](linux/sqlite-profile.json) | [sqlite-profile.json](windows/sqlite-profile.json) |
| Native imports и isolated executable | [native-package.json](linux/native-package.json) | [native-package.json](windows/native-package.json) |
| Startup/memory samples | [startup-memory.json](linux/startup-memory.json) | [startup-memory.json](windows/startup-memory.json) |
| CI source IDs/URLs/archive SHA-256 | [artifact-source.json](linux/artifact-source.json) | [artifact-source.json](windows/artifact-source.json) |

Границы завершённого этапа и оставшиеся работы перечислены в [R1 implementation](../../../RUST-R1-IMPLEMENTATION.md). Пакет закрывает R1; полная матрица Rust acceptance, security/license audit выпуска, exporter recovery, парные Bun/Rust benchmarks и production cutover остаются открытыми.
