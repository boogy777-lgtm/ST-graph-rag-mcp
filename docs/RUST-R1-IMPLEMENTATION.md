# R1: контракты и работающий Rust-срез

Дата: 7 декабря 2026 года. **R1 завершён: контракты и работающий вертикальный срез проверены на Windows и Linux. Сборка остаётся разработческим этапом миграции; production backend остаётся на Bun.** Основной план: [RUST-MIGRATION-PLAN.md](RUST-MIGRATION-PLAN.md).

Закрывающий пакет ветки `migration/rust-r1` включает commit `1ae97b17a6e37966583d1f75dd52cebd385b2a0f`. [CI run 47757105494](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47757105494) проверил PR merge revision `2ae8e1ccd6dd5d81674c174d202a5c58458ae0fd` на Windows и Linux. Исходные отчёты, SQLite profile, binary bytes/hash и измерения сохранены в [CI evidence](evidence/rust-r1/ci-47757105494/README.md). [Первоначальное Linux evidence](evidence/rust-r1/linux/README.md) сохраняет результаты прежней сборки.

| Проверка итогового пакета R1 | Linux | Windows |
|---|---:|---:|
| Rust unit/integration tests | 83 passed | 86 passed |
| Внешний legacy replay | 131 passed | 131 passed |
| Framing/recovery corpus | 62 passed | 62 passed |
| Process shutdown | 6 passed | 7 passed, включая CONIN$ |
| Native imports и isolated executable | passed | passed, static MSVC CRT |
| Fresh-process startup/memory | 5 successful samples | 5 successful samples |

Первый Windows continuation run выявил незакрытое SQLite-соединение в Python-проверке перед rename. Commit `1ae97b1` закрывает соединение самого verifier; проверка блокировки/переименования сохранена. Итоговый run выше прошёл полностью, включая реальные Windows handles и stdio cleanup.

## Реализованный интерфейс

Корневой Cargo workspace содержит только `stgraph-core` и `stgraph-app`; `trust-platform` остаётся отдельным закреплённым submodule. Toolchain — Rust 1.100.1, edition 2024. Версии прямых зависимостей закреплены точно, транзитивный граф — в Cargo.lock.

| Поверхность | Что работает сейчас | Граница проверки |
|---|---|---|
| MCP | initialize, version negotiation, tools/list, resources/list, ping; инструменты `references`, `call_hierarchy`, `get_version`, `reset_graph` | В списке и `get_version.features` ровно четыре реализованных инструмента. Остальные 17 не объявлены готовыми. |
| Ресурсы | `st://files/list`, включая исходные timestamp/поля и ограничение списка | Остальные static/template resource reads ещё не перенесены. Поле `resourceTemplates` сохраняется; SDK integration test проверяет также непустые три templates. |
| Source | Immutable SourceSnapshot/SourceRevision, bounded single-open reader, decoded-string SHA256 | 35 реальных Bun byte/UTF-16/hash fixtures. Reader ещё не подключён к R3 index pipeline и не обещает OS-атомарность конкурентной записи. |
| SQLite | Реальная v5 DB, legacy cleanup v3, v4→v5, queries, reset, backup, cancellation, close | Snapshot publication и остальные repositories относятся к R2. Нет имитации индекса через заранее встроенные ответы. |
| HTTP | Порты 61131–61200 на loopback, `/healthz`, встроенные реальные Vite assets, MIME, HTTP SPA fallback, API/assets 404, discovery files | WS и action endpoints возвращают явный 501. Рабочие analytics, index/export actions и browser suite на Rust остаются R4. |
| CLI | no-args/serve, help, version и проверенные legacy ошибки | Выполнение `export-obsidian` пока явно завершается ошибкой. Справка сохранена как контракт; успешная операция не имитируется. |
| LSP | Ограниченный Content-Length codec, request book, UTF-16 boundary, child owner и bounded shutdown | Проверяется переносимым fake child. Настоящий Trust, readiness, diagnostics и индексирование — R3. |

Реальный маршрут инструментов: MCP codec → typed application operation → workspace → выделенный SQLite thread → presentation. Blocking SQL не выполняется в Tokio worker. Reset проходит через отдельную ограниченную очередь мутаций workspace. Pure core сейчас содержит immutable SourceSnapshot/SourceRevision и UTF-16 index; будущие domain/graph/page models ещё не объявлены реализованными.

## Сохранение внешнего контракта

[Corpus](../test/fixtures/rust-migration/README.md) записан с работающего Bun baseline `85296773d02bd1dd9ac0df482e27b785be55faa1`. Он включает 21 advertised schema, принимаемые codecs всех инструментов, реальные protocol exchanges, CLI stdout/stderr и seeded v5 DB. Проверка provenance подтверждает отсутствие изменений production source между этим baseline и исходным main для начала Rust-работы.

Внешний [replay](../scripts/verify-rust-r1.py) восстанавливает captured schema/строки в отдельном workspace и запускает собранный Rust executable. В runtime PATH отсутствуют Bun/Node, Trust намеренно недоступен. Query/reset path не требует анализатора. Для текущего среза каталог отфильтрован по четырём инструментам и одному ресурсу; это явная проекция, а не заявление о паритете всех 21 инструментов.

Сравниваются порядок массивов, отсутствующие поля, null, error envelopes и точная внутренняя JSON-строка в `content[].text`. В частности:

- `arguments` omitted, null, string и array остаются разными случаями;
- скрытый `directory` принимается прежним codec, но не добавляется в advertised schema;
- success не получает навязанных `type`, `structuredContent` или `isError:false`;
- tool validation error, JSON-RPC error и бизнес-ответ `success:false` сохраняют разные envelopes;
- старое protocol negotiation и ошибка неизвестного метода воспроизводятся;
- resource DTO сохраняет IDs/абсолютные пути, а tool presentation применяет прежние правила удаления вложенных полей и нормализации пути.

`CompatService` использует публичный `rmcp::Service`/`CustomResult`. `LegacyTransport` использует ограниченный восстанавливаемый line decoder перед SDK и сохраняет argument presence до десериализации SDK. Ошибочная строка не обрывает соединение; raw line limit 16 MiB, parser recursion budget и lone-surrogate rejection являются явными D-MCP дельтами. Это локальные адаптеры без fork SDK и без исправления готовых stdout JSON-строк. Progress token 0 и string проверены через реальный SDK server и raw duplex client.

Решения и старые наблюдения находятся в [реестре](RUST-R1-CONTRACT-DECISIONS.md); точные выбранные defaults/ranges/cursors/DTO/budgets — в [контракте rust-v1](RUST-R1-TARGET-CONTRACT.md). 160 numeric, 22 URI, 15 graph и 24 search baseline probes отделены от целевых fixtures. Шесть reference probes на настоящих SQLite/regex подтверждают механизмы поиска и общей страницы, но не регистрируют отсутствующие runtime tools.

## Владение ресурсами и проверенные отказы

SQLite connection создаётся и закрывается одним owner thread. Доступны типизированные jobs через bounded queue; raw SQL не выдаётся MCP handlers. Progress hook принадлежит текущей job и снимается до следующей. Поздняя отмена не меняет уже committed результат, а потеря receiver не превращает принятую job в неизвестную транзакцию. Backup использует SQLite API и включает данные живого WAL; существующий target не перезаписывается.

Workspace registry ограничен восемью владельцами. Конкурентные открытия одного canonical path разделяют один startup. Presentation получает отдельно captured lexical path: Windows canonical `\\?\` prefix и symlink identity не должны незаметно менять публичные строки. Failed startup допускает повтор после исправления и не исчерпывает registry. Общий owned shutdown дожидается startup, coordinator и DB close; отмена отдельного ожидающего не отменяет cleanup и не заставляет второго вернуть успех раньше закрытия БД.

HTTP startup публикует port/url через staged same-directory replacement. При частичном сбое восстанавливаются прежние bytes. Shutdown сначала останавливает listener, затем восстанавливает только собственное текущее содержимое discovery files; более поздние чужие записи сохраняются. Cleanup стартует в отдельной owned task, поэтому отмена ожидающего не оставляет файлы. Graceful HTTP shutdown имеет отдельный deadline и abort/join fallback.

LSP codec проверяет размеры header/body до reserve, явный вид envelope и UTF-8 byte length. Request book различает numeric и string IDs, входящие и исходящие запросы, поколения и late replies. ManagedChild выполняет shutdown/exit, отвечает на server requests во время закрытия, ограничивает stderr и при необходимости делает kill + wait. Это ещё не concurrent LspSession actor для индексации.

## Stdio и восстановление transport

Повреждённые JSON/envelope, oversized line и превышение nesting budget отбрасываются без потери следующей корректной строки. На соединение выдаётся не более одной stderr-диагностики каждого класса; flood из 4096 ошибочных строк не создаёт неограниченный лог. Invalid UTF-8 transport decoding соответствует Bun, JSON lone surrogate отвергается отдельной D-MCP-SCALAR дельтой без изменения identity. Numeric RPC IDs/progress tokens сохраняют safe-integer диапазон и эквивалентные формы 1/1.0/1e0.

Windows stdio использует два owned потока с буферами по 64 KiB и опубликованную безопасную обёртку CancelSynchronousIo. Cleanup повторяет отмену, закрывая гонку перед входом в read/write, и join-ит завершившиеся потоки. Бюджет 3 s; неподтверждённое завершение нестандартного device возвращает ошибку, а не успешное освобождение. Flush подтверждается только после фактической записи принятых bytes. В обычном режиме нет polling. На Linux сохраняется pipe-based SDK transport; StopWriter прерывает заблокированный stdout при сигнале. Настоящая ошибка write/flush также запускает shutdown и сохраняется владельцем: закрытый stdout при открытом stdin завершает процесс кодом 1 после cleanup на обеих ОС. Ошибка внутренней MCP-задачи QuitReason::JoinError не превращается в успех.

SIGINT/SIGTERM и Windows Ctrl+C/Ctrl+Break регистрируются до публикации discovery. Внешний suite проверяет сигнал до initialize, после реального DB query, при partial frame и при клиенте, переставшем читать stdout; stdin остаётся открытым до завершения процесса. Отдельно проверяется EOF с брошенным stdout: SDK drain 5 s и transport close 3 s ограничивают ожидание, output loss фиксируется явно. Этот сценарий доказывает cleanup, а не доставку брошенных клиентом ответов. Windows CONIN$ проверяет остановку чтения, не Unicode-совместимость MCP через консоль.

## Воспроизводимая сборка и проверки

Нужны закреплённый Rust toolchain, C compiler для bundled SQLite, Bun 1.4.5 для сборки UI и Python 3.12+ для внешнего replay. Bun/Node не нужны собранному Rust-срезу во время работы.

Из корня репозитория в PowerShell:

```powershell
Push-Location src/ui
bun install --frozen-lockfile
bun run build
Pop-Location
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked --target x86_64-pc-windows-msvc -- -D warnings
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo build --locked --release --target x86_64-pc-windows-msvc -p stgraph-app
python scripts/verify-rust-r1.py target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/contract-replay.json
python scripts/check-mcp-framing.py --verify target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/framing-contract.json
python scripts/verify-rust-shutdown.py target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/shutdown-contract.json
python scripts/verify-rust-package.py target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/native-package.json
python scripts/measure-rust-r1.py target/x86_64-pc-windows-msvc/release/st-graph-rag-mcp.exe --evidence artifacts/startup-memory.json
```

На Linux UI собирается теми же двумя Bun-командами из `src/ui`; Cargo target — `x86_64-unknown-linux-gnu`, executable не имеет `.exe`. Для native локальной сборки допустимо не указывать `--target`; тогда бинарник находится в `target/release/`.

`build.rs` требует реальный `src/ui/dist/index.html`; пустой asset fallback отсутствует. Bundled UI фиксируется в artifact на этапе компиляции. После изменения UI его нужно пересобрать перед Cargo.

| Проверка | Где находится |
|---|---|
| Legacy protocol/CLI/HTTP и запуск без JS runtime | `scripts/verify-rust-r1.py`, `test/fixtures/rust-migration/` |
| Source byte/text/hash/UTF-16 и ограниченное чтение | `tests/source_contract.rs`, `src/source.rs`, `source-snapshots.json` |
| Malformed MCP/oversize/recovery и ограниченная диагностика | `src/mcp/wire.rs`, `scripts/check-mcp-framing.py` |
| Signal/EOF, open stdin, blocked stdout, Windows console | `src/stdio.rs`, `scripts/verify-rust-shutdown.py` |
| Native imports/CRT, isolated package, 5 startup/RSS samples | `scripts/verify-rust-package.py`, `scripts/measure-rust-r1.py` |
| SDK extensions, argument presence, progress token | `crates/stgraph-app/tests/mcp_contract.rs` |
| DB schema/query/reset/migrations/backup и transactional cancellation | `crates/stgraph-app/tests/store_contract.rs`, `crates/stgraph-app/src/store/tests.rs` |
| Concurrent startup, retry, shutdown cancellation, logical path | `crates/stgraph-app/tests/workspace_contract.rs`, `src/workspace.rs` |
| Port-file rollback/ownership, listener release, request pre-cancel | `crates/stgraph-app/tests/http_lifecycle.rs` |
| Framing, IDs, deadlines, child lifecycle, UTF-16 | `crates/stgraph-app/tests/lsp_protocol.rs`, `lsp_process.rs`, `crates/stgraph-core/src/source.rs` |
| Askama/regex/tempfile/URI/WalkDir/Clap/body limit API probes | `crates/stgraph-app/tests/dependency_mechanisms.rs` |

Отдельный [Rust CI](../.github/workflows/rust-ci.yml) выполняет fmt, Clippy, tests, release build и внешний replay на Windows/Linux. Он публикует разработческий binary, contract report, SQLite compile options, фактическое feature tree и build/dependency inventory. Существующий Bun production CI сохраняет свою область проверки. Библиотечные probes не считаются реализацией exporter recovery, search flags или продукта целиком.

## Завершение R1 и последующие этапы

Контракты D-* выбраны; source, framing и shutdown механизмы реализованы. Итоговый Windows/Linux CI подтвердил отмену чтения/записи, освобождение SQLite handles, native imports, Windows static CRT и запуск одиночного executable без Bun/Node. Windows CONIN$ case проверяет завершение чтения консоли. Linux package gate фиксирует системные GNU dependencies и фактическую GLIBC floor конкретного artifact. Исходные результаты и SHA-256 находятся в [CI evidence](evidence/rust-r1/ci-47757105494/README.md).

R1 measurements выполняют пять новых процессов/временных workspace, проверяют initialize и настоящий seeded DB query и сохраняют raw timing/RSS. OS caches не очищаются; это process-start measurement с Python/stdio overhead, не disk-cold benchmark и не сравнение четырёх инструментов с полным Bun-продуктом. Binary hash, checkout revision и dirty status сохраняются отдельно. Связь со сборкой подтверждается последовательностью CI build → gates → artifact upload.

Следующий этап — **R2: repositories, graph queries и атомарная per-file publication**, затем интеграция R3 с настоящим Trust. Оставшиеся 17 tools/resources, HTTP/WS telemetry, browser acceptance и export относятся к R3–R5. Они не становятся выполненными после выбора контракта или library probe.

Security/license audit полного выпуска, ownership migration/recovery exporter, парные Bun/Rust benchmarks, полный GUI gate и OpenCode cutover остаются выпускными требованиями R5/R6 согласно основному плану. Package inventory, текущий малый artifact и пять startup samples не заменяют эти проверки. Production остаётся на Bun до полного паритета; PR №5 остаётся draft.
